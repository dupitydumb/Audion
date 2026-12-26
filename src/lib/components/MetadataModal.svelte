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
        getTrackCoverSrc,
        updateTrackMetadata,
    fingerprintAndIdentifyTrack,
        setTrackRating,
        reextractTrackMetadata,
        addExternalTrack,
        getTrackById,
        type Track,
        type MultiProviderEnrichment,
    } from "$lib/api/tauri";
    import { enrichTrackWithProviders } from "$lib/services/enricher";
    import { patchTrackInStore, addExternalTrackToLibrary } from "$lib/stores/library";
    import { currentTrack, queue } from "$lib/stores/player";
    import { appSettings } from "$lib/stores/settings";
    import { failedImageUrls, markImageFailed, clearImageFailed } from "$lib/utils/imageRetry";
    import { addToast } from "$lib/stores/toast";
    import {
        parseTrackMetadata,
        formatSampleRate,
        formatBitDepth,
        formatChannels,
        formatFileSize,
        formatAudioSpecPill,
        formatMetadataKey,
        type MetadataCategory,
    } from "$lib/utils/metadata";
    import Icon from "$lib/components/Icon.svelte";
    import StarRating from "$lib/components/StarRating.svelte";

    export let track: Track;
    export let onClose: () => void;
    export let onTrackUpdated: ((updated: Track) => void) | undefined = undefined;

    type ModalTab = "metadata" | "properties" | "lyrics";

    let activeTrack: Track = track;
    let enrichLookupSeq = 0;
    $: if (track && track.id !== activeTrack?.id) {
        activeTrack = track;
        enrichLookupSeq += 1;
        lookingUpEnrich = false;
        identifyingFingerprint = false;
        enrichConfidence = null;
        exitEditMode();
        enrichPreview = null;
    }

    let activeTab: ModalTab = "metadata";
    let unregisterBackHandler: (() => void) | null = null;
    let copiedPath = false;

    // Rating / reload / save busy states
    let savingRating = false;
    let reloadingFile = false;
    let savingTags = false;

    // Edit mode state
    let editMode = false;
    let writeToFile = $appSettings.writeMetadataToFile;
    let editCore = {
        title: "",
        artist: "",
        album: "",
        track_number: "",
        disc_number: "",
    };
    let editStandard: Record<string, string> = {};
    let editCustom: Array<{ key: string; value: string; originalKey?: string }> = [];
    let editLyrics = "";
    let removedKeys: Set<string> = new Set();
    let newCustomKey = "";
    let newCustomValue = "";

    // Multi-provider enricher preview state
    let lookingUpEnrich = false;
    let identifyingFingerprint = false;
    let enrichConfidence: number | null = null;
    let enrichPreview: MultiProviderEnrichment | null = null;
    let enrichSelectedFields: Record<string, boolean> = {};

    const EDITABLE_STANDARD_FIELDS: Array<{ key: string; labelKey: string; fallback: string; placeholder?: string }> = [
        { key: "AlbumArtist", labelKey: "metadata.field.AlbumArtist", fallback: "Album Artist" },
        { key: "Genre", labelKey: "metadata.field.Genre", fallback: "Genre", placeholder: "Rock; Electronic" },
        { key: "Year", labelKey: "metadata.field.Year", fallback: "Year", placeholder: "2024" },
        { key: "RecordingDate", labelKey: "metadata.field.RecordingDate", fallback: "Date", placeholder: "2024-05-12" },
        { key: "TrackTotal", labelKey: "metadata.field.TrackTotal", fallback: "Total Tracks" },
        { key: "DiscTotal", labelKey: "metadata.field.DiscTotal", fallback: "Total Discs" },
        { key: "Composer", labelKey: "metadata.field.Composer", fallback: "Composer" },
        { key: "Producer", labelKey: "metadata.field.Producer", fallback: "Producer" },
        { key: "Conductor", labelKey: "metadata.field.Conductor", fallback: "Conductor" },
        { key: "Label", labelKey: "metadata.field.Label", fallback: "Label" },
        { key: "CatalogNumber", labelKey: "metadata.field.CatalogNumber", fallback: "Catalog #" },
        { key: "ReleaseCountry", labelKey: "metadata.field.ReleaseCountry", fallback: "Country", placeholder: "US" },
        { key: "Bpm", labelKey: "metadata.field.Bpm", fallback: "BPM", placeholder: "120" },
        { key: "InitialKey", labelKey: "metadata.field.InitialKey", fallback: "Musical Key", placeholder: "Am" },
        { key: "Mood", labelKey: "metadata.field.Mood", fallback: "Mood" },
        { key: "Isrc", labelKey: "metadata.field.Isrc", fallback: "ISRC" },
        { key: "Comment", labelKey: "metadata.field.Comment", fallback: "Comment" },
    ];

    const CATEGORY_META: Array<{ id: MetadataCategory; labelKey: string; fallback: string }> = [
        { id: "general", labelKey: "metadata.categoryGeneral", fallback: "General" },
        { id: "credits", labelKey: "metadata.categoryCredits", fallback: "Credits & Composition" },
        { id: "release", labelKey: "metadata.categoryRelease", fallback: "Release & Publishing" },
        { id: "musical", labelKey: "metadata.categoryMusical", fallback: "Musical & ReplayGain" },
        { id: "identifiers", labelKey: "metadata.categoryIdentifiers", fallback: "Identifiers & Links" },
        { id: "custom", labelKey: "metadata.categoryCustom", fallback: "Custom Tags" },
    ];

    $: coverSrc = getTrackCoverSrc(activeTrack);
    $: parsed = parseTrackMetadata(activeTrack);
    $: isCueTrack = Boolean(activeTrack?.path && /#cue=\d+-/i.test(activeTrack.path));
    $: isLocalTrack =
        (!activeTrack.source_type || activeTrack.source_type === "local") &&
        Boolean(activeTrack.path) &&
        !/^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//.test(activeTrack.path);
    $: isUnsavedExternal =
        activeTrack.id <= 0 &&
        Boolean(activeTrack.source_type && activeTrack.external_id);
    $: canPersistTrack = activeTrack.id > 0 || isUnsavedExternal;
    $: audioSpecPill = formatAudioSpecPill(parsed.tech);
    $: hasLyricsTab = Boolean(parsed.lyrics) || editMode;
    $: totalTagCount = parsed.entries.length + (parsed.rating ? 1 : 0);
    $: replayGainEntries = [
        { key: "ReplayGainTrackGain", label: $_("metadata.field.ReplayGainTrackGain", { default: "Track Gain" }), value: parsed.rawTags.ReplayGainTrackGain },
        { key: "ReplayGainTrackPeak", label: $_("metadata.field.ReplayGainTrackPeak", { default: "Track Peak" }), value: parsed.rawTags.ReplayGainTrackPeak },
        { key: "ReplayGainAlbumGain", label: $_("metadata.field.ReplayGainAlbumGain", { default: "Album Gain" }), value: parsed.rawTags.ReplayGainAlbumGain },
        { key: "ReplayGainAlbumPeak", label: $_("metadata.field.ReplayGainAlbumPeak", { default: "Album Peak" }), value: parsed.rawTags.ReplayGainAlbumPeak },
    ].filter((r) => Boolean(r.value));

    onMount(() => {
        unregisterBackHandler = registerBackHandler(() => {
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

    async function ensurePersistedTrackId(): Promise<number> {
        if (activeTrack.id > 0) return activeTrack.id;
        if (!isUnsavedExternal || !activeTrack.source_type || !activeTrack.external_id) {
            throw new Error("Track is not saved in your library");
        }
        const newId = await addExternalTrack({
            title: activeTrack.title || "Unknown Title",
            artist: activeTrack.artist || "Unknown Artist",
            album: activeTrack.album ?? undefined,
            duration: activeTrack.duration ?? undefined,
            cover_url: activeTrack.cover_url ?? undefined,
            source_type: activeTrack.source_type,
            external_id: activeTrack.external_id,
            format: activeTrack.format ?? undefined,
            bitrate: activeTrack.bitrate ?? undefined,
            stream_url: activeTrack.path && /^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//.test(activeTrack.path)
                ? activeTrack.path
                : undefined,
            track_number: activeTrack.track_number ?? undefined,
            disc_number: activeTrack.disc_number ?? undefined,
            genre: activeTrack.genre ?? undefined,
            metadata_json: activeTrack.metadata_json ?? undefined,
        });
        const persisted = await getTrackById(newId);
        if (persisted) {
            activeTrack = persisted;
            addExternalTrackToLibrary(persisted);
        } else {
            activeTrack = { ...activeTrack, id: newId };
        }
        return newId;
    }

    function applyTrackUpdate(updated: Track) {
        activeTrack = updated;
        patchTrackInStore(updated);
        const matchesTrack = (t: Track | null | undefined) =>
            Boolean(t) &&
            (t!.id === updated.id ||
                (Boolean(t!.external_id) &&
                    t!.external_id === updated.external_id &&
                    t!.source_type === updated.source_type));
        if (matchesTrack($currentTrack)) {
            currentTrack.set({ ...$currentTrack!, ...updated });
        }
        queue.update((items) => {
            let changed = false;
            const next = items.map((item) => {
                if (!matchesTrack(item)) return item;
                changed = true;
                return { ...item, ...updated };
            });
            return changed ? next : items;
        });
        onTrackUpdated?.(updated);
    }

    async function copyPath() {
        if (!activeTrack.path) return;
        try {
            await navigator.clipboard.writeText(activeTrack.path);
            copiedPath = true;
            addToast($_("common.copiedToClipboard", { default: "Path copied to clipboard" }), "success", 2000);
            setTimeout(() => {
                copiedPath = false;
            }, 1500);
        } catch {
            addToast($_("common.copyFailed", { default: "Failed to copy path" }), "error");
        }
    }

    async function handleRatingChange(nextRating: number | null) {
        if (savingRating || !canPersistTrack) return;
        savingRating = true;
        try {
            const trackId = await ensurePersistedTrackId();
            const updated = await setTrackRating(
                trackId,
                nextRating,
                isLocalTrack && $appSettings.writeMetadataToFile,
            );
            applyTrackUpdate(updated);
        } catch (err) {
            console.error("[MetadataModal] Rating update failed:", err);
            addToast($_("metadata.ratingSaveFailed", { default: "Failed to update rating" }), "error");
        } finally {
            savingRating = false;
        }
    }

    async function handleReloadFromFile() {
        if (!isLocalTrack || reloadingFile) return;
        reloadingFile = true;
        try {
            const updated = await reextractTrackMetadata(activeTrack.id);
            applyTrackUpdate(updated);
            if (editMode) enterEditMode();
            addToast($_("metadata.reloadedFromFile", { default: "Reloaded tags from file" }), "success", 2000);
        } catch (err) {
            console.error("[MetadataModal] Reload failed:", err);
            addToast(String(err), "error");
        } finally {
            reloadingFile = false;
        }
    }

    function enterEditMode() {
        editCore = {
            title: activeTrack.title ?? parsed.rawTags.TrackTitle ?? "",
            artist: activeTrack.artist ?? parsed.rawTags.TrackArtist ?? "",
            album: activeTrack.album ?? parsed.rawTags.AlbumTitle ?? "",
            track_number: activeTrack.track_number ? String(activeTrack.track_number) : (parsed.rawTags.TrackNumber ?? ""),
            disc_number: activeTrack.disc_number ? String(activeTrack.disc_number) : (parsed.rawTags.DiscNumber ?? ""),
        };

        const std: Record<string, string> = {};
        for (const f of EDITABLE_STANDARD_FIELDS) {
            std[f.key] = parsed.rawTags[f.key] ?? "";
        }
        // Include any additional standard tags already present on the file
        for (const entry of parsed.entries) {
            if (
                !entry.isCustom &&
                !(entry.key in std) &&
                !["TrackTitle", "TrackArtist", "AlbumTitle", "TrackNumber", "DiscNumber", "TagPlayCount"].includes(entry.key)
            ) {
                std[entry.key] = entry.value;
            }
        }
        editStandard = std;
        editCustom = parsed.customEntries.map((e) => ({
            key: e.key,
            value: e.value,
            originalKey: e.key,
        }));
        editLyrics = parsed.lyrics ?? "";
        removedKeys = new Set();
        newCustomKey = "";
        newCustomValue = "";
        writeToFile = $appSettings.writeMetadataToFile;
        editMode = true;
    }

    function exitEditMode() {
        editMode = false;
        newCustomKey = "";
        newCustomValue = "";
    }

    function addCustomTag() {
        const cleanKey = newCustomKey.trim().replace(/^_+/, "");
        const cleanVal = newCustomValue.trim();
        if (!cleanKey || !cleanVal) return;
        const existingIdx = editCustom.findIndex(
            (c) => c.key.toLowerCase() === cleanKey.toLowerCase(),
        );
        if (existingIdx >= 0) {
            editCustom[existingIdx] = { ...editCustom[existingIdx], value: cleanVal };
            editCustom = [...editCustom];
        } else {
            editCustom = [...editCustom, { key: cleanKey, value: cleanVal }];
        }
        removedKeys.delete(cleanKey);
        newCustomKey = "";
        newCustomValue = "";
    }

    function removeCustomTag(index: number) {
        const target = editCustom[index];
        if (target?.originalKey) {
            removedKeys.add(target.originalKey);
        } else if (target?.key) {
            removedKeys.add(target.key);
        }
        editCustom = editCustom.filter((_, i) => i !== index);
    }

    function handleWriteToFileToggle(e: Event) {
        const checked = (e.target as HTMLInputElement).checked;
        writeToFile = checked;
        appSettings.setWriteMetadataToFile(checked);
    }

    async function handleSaveEdits() {
        if (savingTags) return;
        savingTags = true;
        try {
            // Auto-commit pending custom tag row if user filled both fields without clicking +
            if (newCustomKey.trim() && newCustomValue.trim()) {
                addCustomTag();
            }

            const nextMeta: Record<string, unknown> = {};
            if (parsed.tech) {
                nextMeta._tech = parsed.tech;
            }
            if (parsed.rating !== null) {
                nextMeta.Rating = String(parsed.rating);
            }
            if (parsed.tagPlayCount !== null) {
                nextMeta.TagPlayCount = String(parsed.tagPlayCount);
            }

            const trackNum = parseInt(editCore.track_number, 10);
            const discNum = parseInt(editCore.disc_number, 10);
            const trimmedTitle = editCore.title.trim();
            const trimmedArtist = editCore.artist.trim();
            const trimmedAlbum = editCore.album.trim();

            if (trimmedTitle) nextMeta.TrackTitle = trimmedTitle;
            if (trimmedArtist) nextMeta.TrackArtist = trimmedArtist;
            if (trimmedAlbum) nextMeta.AlbumTitle = trimmedAlbum;
            else removedKeys.add("AlbumTitle");

            if (Number.isFinite(trackNum) && trackNum > 0) nextMeta.TrackNumber = String(trackNum);
            else if (parsed.rawTags.TrackNumber) removedKeys.add("TrackNumber");

            if (Number.isFinite(discNum) && discNum > 0) nextMeta.DiscNumber = String(discNum);
            else if (parsed.rawTags.DiscNumber) removedKeys.add("DiscNumber");

            for (const [k, v] of Object.entries(editStandard)) {
                const tv = v.trim();
                if (tv) {
                    nextMeta[k] = tv;
                    removedKeys.delete(k);
                } else if (parsed.rawTags[k]) {
                    removedKeys.add(k);
                }
            }

            for (const row of editCustom) {
                const ck = row.key.trim().replace(/^_+/, "");
                const cv = row.value.trim();
                if (row.originalKey && row.originalKey !== ck) {
                    removedKeys.add(row.originalKey);
                }
                if (ck && cv) {
                    nextMeta[ck] = cv;
                    removedKeys.delete(ck);
                } else if (ck) {
                    removedKeys.add(ck);
                }
            }

            const trimmedLyrics = editLyrics.trim();
            if (trimmedLyrics) {
                nextMeta.Lyrics = trimmedLyrics;
                removedKeys.delete("Lyrics");
            } else if (parsed.lyrics) {
                removedKeys.add("Lyrics");
                removedKeys.add("UnsyncLyrics");
            }

            const trackId = await ensurePersistedTrackId();
            const updated = await updateTrackMetadata(
                trackId,
                {
                    title: trimmedTitle || undefined,
                    artist: trimmedArtist || undefined,
                    album: trimmedAlbum || null,
                    track_number: Number.isFinite(trackNum) && trackNum > 0 ? trackNum : null,
                    disc_number: Number.isFinite(discNum) && discNum > 0 ? discNum : null,
                    metadata_json: JSON.stringify(nextMeta),
                    removed_keys: Array.from(removedKeys),
                },
                isLocalTrack && writeToFile,
            );

            applyTrackUpdate(updated);
            exitEditMode();
            addToast(
                isLocalTrack && writeToFile
                    ? $_("metadata.savedWithFile", { default: "Metadata saved to library and audio file" })
                    : $_("metadata.saved", { default: "Metadata saved" }),
                "success",
                2500,
            );
        } catch (err) {
            console.error("[MetadataModal] Save failed:", err);
            addToast($_("metadata.saveFailed", { default: "Failed to save metadata" }) + `: ${err}`, "error");
        } finally {
            savingTags = false;
        }
    }

    // ── Multi-Provider Enricher Preview (MusicBrainz + Deezer + iTunes + Discogs) ─

    interface EnrichDiffRow {
        id: string;
        label: string;
        current: string;
        proposed: string;
        source: string;
    }

    const ENRICH_FIELD_ORDER: Array<{ id: string; fallback: string }> = [
        { id: "title", fallback: "Title" },
        { id: "artist", fallback: "Artist" },
        { id: "album", fallback: "Album" },
        { id: "AlbumArtist", fallback: "Album Artist" },
        { id: "Genre", fallback: "Genre" },
        { id: "STYLE", fallback: "Style" },
        { id: "Year", fallback: "Year" },
        { id: "ReleaseDate", fallback: "Release Date" },
        { id: "Bpm", fallback: "BPM" },
        { id: "Label", fallback: "Label" },
        { id: "CatalogNumber", fallback: "Catalog #" },
        { id: "ReleaseCountry", fallback: "Country" },
        { id: "OriginalMediaType", fallback: "Media Type" },
        { id: "Barcode", fallback: "Barcode" },
        { id: "track_number", fallback: "Track #" },
        { id: "TrackTotal", fallback: "Total Tracks" },
        { id: "disc_number", fallback: "Disc #" },
        { id: "DiscTotal", fallback: "Total Discs" },
        { id: "Composer", fallback: "Composer" },
        { id: "Producer", fallback: "Producer" },
        { id: "Engineer", fallback: "Engineer" },
        { id: "MixEngineer", fallback: "Mix Engineer" },
        { id: "Remixer", fallback: "Remixer" },
        { id: "Conductor", fallback: "Conductor" },
        { id: "ParentalAdvisory", fallback: "Parental Advisory" },
        { id: "Isrc", fallback: "ISRC" },
        { id: "MusicBrainzRecordingId", fallback: "MB Recording ID" },
        { id: "MusicBrainzReleaseId", fallback: "MB Release ID" },
        { id: "MusicBrainzArtistId", fallback: "MB Artist ID" },
        { id: "AcoustId", fallback: "AcoustID" },
        { id: "Rating", fallback: "Rating" },
    ];

    function getCurrentFieldValue(fieldId: string): string {
        switch (fieldId) {
            case "title":
                return activeTrack.title ?? "";
            case "artist":
                return activeTrack.artist ?? "";
            case "album":
                return activeTrack.album ?? "";
            case "track_number":
                return activeTrack.track_number ? String(activeTrack.track_number) : "";
            case "disc_number":
                return activeTrack.disc_number ? String(activeTrack.disc_number) : "";
            case "Rating":
                return parsed.rating ? String(parsed.rating) : "";
            default:
                return parsed.rawTags[fieldId] ?? "";
        }
    }

    function buildEnrichDiffRows(preview: MultiProviderEnrichment | null): EnrichDiffRow[] {
        if (!preview || !preview.found) return [];
        const rows: EnrichDiffRow[] = [];
        const seen = new Set<string>();

        for (const spec of ENRICH_FIELD_ORDER) {
            const hit = preview.fields[spec.id];
            if (!hit || !hit.value.trim()) continue;
            seen.add(spec.id);
            const current = getCurrentFieldValue(spec.id);
            if (hit.value.trim() === current.trim()) continue;
            const i18nKey =
                spec.id === "title"
                    ? "metadata.field.TrackTitle"
                    : spec.id === "artist"
                      ? "metadata.field.TrackArtist"
                      : spec.id === "album"
                        ? "metadata.field.AlbumTitle"
                        : spec.id === "track_number"
                          ? "metadata.field.TrackNumber"
                          : spec.id === "disc_number"
                            ? "metadata.field.DiscNumber"
                            : `metadata.field.${spec.id}`;
            rows.push({
                id: spec.id,
                label: $_(i18nKey, { default: spec.fallback }),
                current,
                proposed: hit.value.trim(),
                source: hit.source,
            });
        }

        // Include any extra fields returned by providers outside ENRICH_FIELD_ORDER
        for (const [id, hit] of Object.entries(preview.fields)) {
            if (seen.has(id) || id === "AcoustIdFingerprint" || !hit?.value?.trim()) continue;
            const current = getCurrentFieldValue(id);
            if (hit.value.trim() === current.trim()) continue;
            rows.push({
                id,
                label: $_(`metadata.field.${id}`, { default: formatMetadataKey(id) }),
                current,
                proposed: hit.value.trim(),
                source: hit.source,
            });
        }

        // Surface enriched cover art if returned and different from current cover_url (ME-02)
        const proposedCover = preview.cover_url?.trim() || "";
        const currentCover = activeTrack.cover_url?.trim() || "";
        if (proposedCover && proposedCover !== currentCover) {
            rows.push({
                id: "cover_url",
                label: $_("metadata.field.CoverArt", { default: "Cover Art" }),
                current: currentCover ? $_("metadata.existingCover", { default: "Existing cover" }) : "",
                proposed: proposedCover,
                source: preview.providers_matched[0] || "enricher",
            });
        }

        return rows;
    }

    $: enabledBuiltInEnrichers = (
        ["musicbrainz", "deezer", "itunes", "discogs"] as const
    ).filter((id) => $appSettings.metadataEnricherProviders?.[id] !== false);
    $: includePluginEnrichers = $appSettings.metadataEnricherProviders?.plugins !== false;
    $: hasAnyEnricherEnabled = enabledBuiltInEnrichers.length > 0 || includePluginEnrichers;

    $: enrichDiffRows = buildEnrichDiffRows(enrichPreview);

    async function handleIdentifyFingerprint() {
        if (identifyingFingerprint || lookingUpEnrich) return;
        if (!isLocalTrack || isCueTrack || !activeTrack.path) {
            addToast("Audio fingerprinting is only available for local audio files", "info");
            return;
        }
        const apiKey = $appSettings.acoustIdApiKey?.trim();
        if (!apiKey) {
            addToast(
                $_("metadata.acoustIdKeyMissing", {
                    default: "Add a free AcoustID API key in Settings → Storage & Metadata first",
                }),
                "info",
            );
            return;
        }
        const reqSeq = ++enrichLookupSeq;
        const reqTrackId = activeTrack.id;
        identifyingFingerprint = true;
        enrichConfidence = null;
        enrichPreview = null;
        try {
            const res = await fingerprintAndIdentifyTrack(
                activeTrack.path,
                apiKey,
                activeTrack.duration ? Math.round(activeTrack.duration) : null,
                null,
                enabledBuiltInEnrichers,
            );
            if (reqSeq !== enrichLookupSeq || activeTrack.id !== reqTrackId) return;
            if (!res.found || !res.enrichment.found) {
                addToast(
                    $_("metadata.acoustIdNoMatch", {
                        default: "No AcoustID fingerprint match found for this audio file",
                    }),
                    "info",
                );
                return;
            }
            enrichConfidence = res.score;
            enrichPreview = res.enrichment;
            const rows = buildEnrichDiffRows(res.enrichment);
            if (rows.length === 0) {
                addToast(
                    $_("metadata.enrichAlreadyUpToDate", {
                        default: "Track metadata already matches online databases",
                    }),
                    "info",
                );
                enrichPreview = null;
                return;
            }
            const nextSel: Record<string, boolean> = {};
            for (const r of rows) nextSel[r.id] = r.id !== "Rating";
            enrichSelectedFields = nextSel;
        } catch (err) {
            if (reqSeq !== enrichLookupSeq) return;
            console.error("[MetadataModal] AcoustID fingerprint failed:", err);
            addToast(
                $_("metadata.acoustIdFailed", { default: "Audio fingerprint lookup failed" }) + `: ${err}`,
                "error",
            );
        } finally {
            if (reqSeq === enrichLookupSeq) {
                identifyingFingerprint = false;
            }
        }
    }

    async function handleLookupEnrich() {
        if (lookingUpEnrich) return;
        if (!$appSettings.metadataEnricherEnabled || !hasAnyEnricherEnabled) {
            addToast(
                $_("metadata.enrichNoProviders", {
                    default: "Enable at least one metadata provider in Settings",
                }),
                "info",
            );
            return;
        }
        const artist = activeTrack.artist?.trim();
        const title = activeTrack.title?.trim();
        if (!artist || !title) {
            addToast(
                $_("metadata.enrichNeedsArtistTitle", {
                    default: "Track needs both Artist and Title to fetch metadata",
                }),
                "info",
            );
            return;
        }
        const reqSeq = ++enrichLookupSeq;
        const reqTrackId = activeTrack.id;
        const reqExternalId = activeTrack.external_id ?? null;
        lookingUpEnrich = true;
        enrichConfidence = null;
        enrichPreview = null;
        try {
            const res = await enrichTrackWithProviders(activeTrack, {
                builtInProviders: enabledBuiltInEnrichers,
                includePlugins: includePluginEnrichers,
            });
            if (
                reqSeq !== enrichLookupSeq ||
                activeTrack.id !== reqTrackId ||
                (activeTrack.external_id ?? null) !== reqExternalId
            ) {
                return;
            }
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
            const rows = buildEnrichDiffRows(res);
            if (rows.length === 0) {
                addToast(
                    $_("metadata.enrichAlreadyUpToDate", {
                        default: "Track metadata is already up to date",
                    }),
                    "success",
                );
                enrichPreview = null;
                return;
            }
            const nextSel: Record<string, boolean> = {};
            // Pre-check missing fields (keep community Rating opt-in so personal ratings aren't overwritten)
            for (const row of rows) {
                nextSel[row.id] = row.current.trim() === "" && row.id !== "Rating";
            }
            if (!Object.values(nextSel).some(Boolean)) {
                for (const row of rows) {
                    if (row.id !== "Rating") nextSel[row.id] = true;
                }
            }
            enrichSelectedFields = nextSel;
        } catch (err) {
            if (reqSeq !== enrichLookupSeq) return;
            console.error("[MetadataModal] Multi-provider lookup failed:", err);
            addToast(
                $_("metadata.enrichFailed", {
                    default: "Metadata lookup failed",
                }),
                "error",
            );
        } finally {
            if (reqSeq === enrichLookupSeq) {
                lookingUpEnrich = false;
            }
        }
    }

    async function handleApplyEnrichPreview() {
        if (!enrichPreview || savingTags) return;
        const selected = enrichDiffRows.filter((r) => enrichSelectedFields[r.id]);
        if (selected.length === 0) {
            enrichPreview = null;
            return;
        }
        savingTags = true;
        try {
            const nextMeta: Record<string, unknown> = { ...parsed.rawTags };
            if (parsed.tech) nextMeta._tech = parsed.tech;
            if (parsed.rating !== null) nextMeta.Rating = String(parsed.rating);
            if (parsed.lyrics) nextMeta.Lyrics = parsed.lyrics;

            const payload: Record<string, any> = {};
            for (const row of selected) {
                if (row.id === "title") {
                    payload.title = row.proposed;
                    nextMeta.TrackTitle = row.proposed;
                } else if (row.id === "artist") {
                    payload.artist = row.proposed;
                    nextMeta.TrackArtist = row.proposed;
                } else if (row.id === "album") {
                    payload.album = row.proposed;
                    nextMeta.AlbumTitle = row.proposed;
                } else if (row.id === "track_number") {
                    const n = parseInt(row.proposed, 10);
                    if (Number.isFinite(n) && n > 0) {
                        payload.track_number = n;
                        nextMeta.TrackNumber = String(n);
                    }
                } else if (row.id === "disc_number") {
                    const n = parseInt(row.proposed, 10);
                    if (Number.isFinite(n) && n > 0) {
                        payload.disc_number = n;
                        nextMeta.DiscNumber = String(n);
                    }
                } else if (row.id === "cover_url") {
                    payload.cover_url = row.proposed;
                } else {
                    nextMeta[row.id] = row.proposed;
                }
            }
            payload.metadata_json = JSON.stringify(nextMeta);

            const trackId = await ensurePersistedTrackId();
            const updated = await updateTrackMetadata(
                trackId,
                payload,
                isLocalTrack && $appSettings.writeMetadataToFile,
            );
            applyTrackUpdate(updated);
            enrichPreview = null;
            const wroteFile = isLocalTrack && $appSettings.writeMetadataToFile;
            addToast(
                wroteFile
                    ? $_("metadata.enrichAppliedWithFile", {
                          values: { count: selected.length },
                          default: `Applied ${selected.length} enriched field(s) to library and audio file`,
                      })
                    : $_("metadata.enrichApplied", {
                          values: { count: selected.length },
                          default: `Applied ${selected.length} enriched field(s) to library`,
                      }),
                "success",
                2500,
            );
        } catch (err) {
            console.error("[MetadataModal] Apply enrichment failed:", err);
            addToast($_("metadata.saveFailed", { default: "Failed to save metadata" }), "error");
        } finally {
            savingTags = false;
        }
    }

    function handleBackdropClick(e: MouseEvent) {
        if ((e.target as HTMLElement).classList.contains("modal-backdrop")) {
            onClose();
        }
    }

    function handleKeydown(e: KeyboardEvent) {
        if (e.key === "Escape") {
            if (editMode) exitEditMode();
            else onClose();
        }
    }
</script>

<svelte:window on:keydown={handleKeydown} />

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
        aria-label={$_("metadata.title", { default: "Track Properties" })}
    >
        {#if $isMobile}
            <div class="sheet-handle-zone" aria-hidden="true">
                <div class="sheet-handle"></div>
            </div>
        {/if}

        <header class="modal-header">
            <div class="cover-thumb">
                {#if coverSrc && !$failedImageUrls.has(coverSrc)}
                    <img
                        src={coverSrc}
                        alt={activeTrack.album ?? activeTrack.title ?? ""}
                        on:load={() => clearImageFailed(coverSrc)}
                        on:error={() => markImageFailed(coverSrc)}
                    />
                {:else}
                    <Icon name="music" size={22} />
                {/if}
            </div>
            <div class="modal-title">
                <h2>{activeTrack.title ?? $_("common.unknownTrack")}</h2>
                <p class="subtitle">
                    {activeTrack.artist ?? $_("common.unknownArtist")}{activeTrack.album
                        ? " · " + activeTrack.album
                        : ""}
                </p>
                <div class="header-meta-row">
                    <div class="spec-pills">
                        {#if activeTrack.format}
                            <span class="spec-pill accent">{activeTrack.format.toUpperCase()}</span>
                        {/if}
                        {#if audioSpecPill}
                            <span class="spec-pill">{audioSpecPill}</span>
                        {/if}
                        {#if activeTrack.bitrate}
                            <span class="spec-pill">{activeTrack.bitrate} kbps</span>
                        {/if}
                        {#if activeTrack.duration}
                            <span class="spec-pill">
                                {Math.floor(activeTrack.duration / 60)}:{String(Math.floor(activeTrack.duration % 60)).padStart(2, "0")}
                            </span>
                        {/if}
                    </div>
                    <StarRating
                        rating={parsed.rating}
                        size={16}
                        disabled={savingRating}
                        onChange={handleRatingChange}
                    />
                </div>
            </div>
            <button class="close-btn" on:click={onClose} aria-label={$_("common.close", { default: "Close" })}>
                <Icon name="x" size={18} />
            </button>
        </header>

        <div class="modal-tabs" role="tablist">
            <button
                type="button"
                role="tab"
                class="tab-btn"
                class:active={activeTab === "metadata"}
                aria-selected={activeTab === "metadata"}
                on:click={() => (activeTab = "metadata")}
            >
                <Icon name="tag" size={14} />
                <span>{$_("metadata.tabMetadata", { default: "Metadata" })}</span>
                {#if totalTagCount > 0}
                    <span class="tab-count">{totalTagCount}</span>
                {/if}
            </button>
            <button
                type="button"
                role="tab"
                class="tab-btn"
                class:active={activeTab === "properties"}
                aria-selected={activeTab === "properties"}
                on:click={() => (activeTab = "properties")}
            >
                <Icon name="sliders" size={14} />
                <span>{$_("metadata.tabProperties", { default: "Properties" })}</span>
            </button>
            {#if hasLyricsTab}
                <button
                    type="button"
                    role="tab"
                    class="tab-btn"
                    class:active={activeTab === "lyrics"}
                    aria-selected={activeTab === "lyrics"}
                    on:click={() => (activeTab = "lyrics")}
                >
                    <Icon name="file-text" size={14} />
                    <span>{$_("metadata.tabLyrics", { default: "Lyrics" })}</span>
                </button>
            {/if}
        </div>

        <div class="modal-body">
            {#if activeTab === "metadata"}
                <!-- Action bar -->
                <div class="action-bar">
                    {#if !editMode}
                        <button
                            type="button"
                            class="action-btn primary"
                            disabled={!canPersistTrack}
                            title={!canPersistTrack
                                ? $_("metadata.unsavedTrackReadOnly", {
                                      default: "Add this track to your library first to edit metadata",
                                  })
                                : undefined}
                            on:click={enterEditMode}
                        >
                            <Icon name="edit" size={14} />
                            <span>{$_("metadata.editTags", { default: "Edit Tags" })}</span>
                        </button>
                        {#if $appSettings.metadataEnricherEnabled}
                            <button
                                type="button"
                                class="action-btn"
                                disabled={lookingUpEnrich || $appSettings.offlineMode || !hasAnyEnricherEnabled}
                                title={$appSettings.offlineMode
                                    ? $_("metadata.enrichOfflineDisabled", { default: "Metadata lookup is unavailable in Offline Mode" })
                                    : !hasAnyEnricherEnabled
                                      ? $_("metadata.enrichNoProviders", { default: "Enable at least one metadata provider in Settings" })
                                      : undefined}
                                on:click={handleLookupEnrich}
                            >
                                <Icon name={lookingUpEnrich ? "loader" : "sparkles"} size={14} />
                                <span>
                                    {lookingUpEnrich
                                        ? $_("metadata.lookingUpMb", { default: "Looking up…" })
                                        : $_("metadata.enrichAll", { default: "Enrich Metadata" })}
                                </span>
                            </button>
                        {/if}
                        {#if isLocalTrack && !isCueTrack && $appSettings.metadataEnricherEnabled}
                            <button
                                type="button"
                                class="action-btn"
                                disabled={identifyingFingerprint || lookingUpEnrich || $appSettings.offlineMode}
                                title={$appSettings.offlineMode
                                    ? $_("metadata.enrichOfflineDisabled", { default: "Metadata lookup is unavailable in Offline Mode" })
                                    : $_("metadata.identifyAcoustIdHint", { default: "Identify song by audio fingerprint (works even without Artist or Title tags)" })}
                                on:click={handleIdentifyFingerprint}
                            >
                                <Icon name={identifyingFingerprint ? "loader" : "activity"} size={14} />
                                <span>
                                    {identifyingFingerprint
                                        ? $_("metadata.fingerprinting", { default: "Fingerprinting…" })
                                        : $_("metadata.identifyAcoustId", { default: "Identify (AcoustID)" })}
                                </span>
                            </button>
                        {/if}
                        {#if isLocalTrack}
                            <button
                                type="button"
                                class="action-btn"
                                disabled={reloadingFile}
                                on:click={handleReloadFromFile}
                                title={$_("metadata.reloadFromFileHint", { default: "Re-read all embedded tags from the audio file on disk" })}
                            >
                                <Icon name={reloadingFile ? "loader" : "refresh"} size={14} />
                                <span>{$_("metadata.reloadFromFile", { default: "Reload from File" })}</span>
                            </button>
                        {/if}
                    {:else}
                        <span class="edit-banner">
                            <Icon name="edit" size={14} />
                            {$_("metadata.editingMode", { default: "Editing track metadata" })}
                        </span>
                    {/if}
                </div>

                {#if !isLocalTrack}
                    <div class="source-scope-notice">
                        <Icon name="info" size={14} />
                        <span>
                            {$_("metadata.remoteDbOnlyNotice", {
                                default: "Stored in Audion library only — remote/plugin source metadata is read-only.",
                            })}
                        </span>
                    </div>
                {/if}

                <!-- Multi-provider preview diff card -->
                {#if enrichPreview && enrichDiffRows.length > 0 && !editMode}
                    <section class="mb-preview-card">
                        <div class="mb-preview-header">
                            <div>
                                <h4>{$_("metadata.enrichPreviewTitle", { default: "Enriched Metadata Found" })}</h4>
                                <div class="provider-pills">
                                    {#each enrichPreview.providers_matched as prov}
                                        <span class="provider-pill">{prov}</span>
                                    {/each}
                                    {#if enrichConfidence !== null}
                                        <span class="provider-pill">{Math.round(enrichConfidence * 100)}% match</span>
                                    {/if}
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
                                    <input
                                        type="checkbox"
                                        bind:checked={enrichSelectedFields[row.id]}
                                    />
                                    <span class="mb-diff-key">{row.label}</span>
                                    <span class="mb-diff-vals">
                                        {#if row.id === "cover_url"}
                                            {#if row.current}
                                                <span class="mb-old">{row.current}</span>
                                                <span class="mb-arrow">→</span>
                                            {/if}
                                            <img
                                                src={row.proposed}
                                                alt={row.label}
                                                class="enrich-cover-thumb"
                                                loading="lazy"
                                            />
                                            <span class="mb-new">{$_("metadata.newCoverArt", { default: "New cover art" })}</span>
                                        {:else}
                                            {#if row.current}
                                                <span class="mb-old">{row.current}</span>
                                                <span class="mb-arrow">→</span>
                                            {/if}
                                            <span class="mb-new">{row.proposed}</span>
                                        {/if}
                                        <span class="source-tag">{row.source}</span>
                                    </span>
                                </label>
                            {/each}
                        </div>
                        <div class="mb-preview-actions">
                            <button type="button" class="action-btn" on:click={() => (enrichPreview = null)}>
                                {$_("common.cancel", { default: "Cancel" })}
                            </button>
                            <button
                                type="button"
                                class="action-btn primary"
                                disabled={savingTags}
                                on:click={handleApplyEnrichPreview}
                            >
                                <Icon name="check" size={14} />
                                <span>{$_("metadata.applySelected", { default: "Apply Selected" })}</span>
                            </button>
                        </div>
                    </section>
                {/if}

                {#if !editMode}
                    <!-- Categorized foobar2000-style metadata view -->
                    {#if parsed.entries.length > 0 || parsed.rating !== null}
                        {#each CATEGORY_META as cat}
                            {@const items = parsed.byCategory[cat.id]}
                            {#if items.length > 0 || (cat.id === "general" && parsed.rating !== null)}
                                <section class="metadata-section">
                                    <h3 class="section-label">
                                        {$_(cat.labelKey, { default: cat.fallback })}
                                        {#if cat.id === "custom"}
                                            <span class="section-badge">{items.length}</span>
                                        {/if}
                                    </h3>
                                    <div class="metadata-grid">
                                        {#if cat.id === "general" && parsed.rating !== null}
                                            <div class="metadata-row">
                                                <span class="meta-key">{$_("metadata.field.Rating", { default: "Rating" })}</span>
                                                <span class="meta-value rating-cell">
                                                    <StarRating rating={parsed.rating} readonly size={14} />
                                                    <span class="rating-num">{parsed.rating} / 5</span>
                                                </span>
                                            </div>
                                        {/if}
                                        {#each items as entry}
                                            <div class="metadata-row">
                                                <span class="meta-key" title={entry.key}>
                                                    {$_(`metadata.field.${entry.key}`, { default: entry.label })}
                                                </span>
                                                <span class="meta-value">{entry.value}</span>
                                            </div>
                                        {/each}
                                    </div>
                                </section>
                            {/if}
                        {/each}
                    {:else}
                        <div class="no-metadata">
                            <p>{$_("metadata.noMetadata")}</p>
                            {#if isLocalTrack}
                                <button type="button" class="action-btn" on:click={handleReloadFromFile} disabled={reloadingFile}>
                                    <Icon name="refresh" size={14} />
                                    <span>{$_("metadata.reloadFromFile", { default: "Reload from File" })}</span>
                                </button>
                            {/if}
                        </div>
                    {/if}
                {:else}
                    <!-- Edit Mode -->
                    <section class="metadata-section">
                        <h3 class="section-label">{$_("metadata.coreFields", { default: "Core Info" })}</h3>
                        <div class="edit-grid">
                            <label class="edit-row">
                                <span class="meta-key">{$_("metadata.field.TrackTitle", { default: "Title" })}</span>
                                <input class="meta-input" type="text" bind:value={editCore.title} />
                            </label>
                            <label class="edit-row">
                                <span class="meta-key">{$_("metadata.field.TrackArtist", { default: "Artist" })}</span>
                                <input class="meta-input" type="text" bind:value={editCore.artist} />
                            </label>
                            <label class="edit-row">
                                <span class="meta-key">{$_("metadata.field.AlbumTitle", { default: "Album" })}</span>
                                <input class="meta-input" type="text" bind:value={editCore.album} />
                            </label>
                            <div class="edit-row split">
                                <span class="meta-key">{$_("metadata.trackAndDisc", { default: "Track / Disc #" })}</span>
                                <div class="split-inputs">
                                    <input class="meta-input" type="number" min="1" placeholder="Track" bind:value={editCore.track_number} />
                                    <input class="meta-input" type="number" min="1" placeholder="Disc" bind:value={editCore.disc_number} />
                                </div>
                            </div>
                        </div>
                    </section>

                    <section class="metadata-section">
                        <h3 class="section-label">{$_("metadata.standardTags", { default: "Standard Tags" })}</h3>
                        <div class="edit-grid">
                            {#each Object.keys(editStandard) as key}
                                {@const fieldDef = EDITABLE_STANDARD_FIELDS.find((f) => f.key === key)}
                                <label class="edit-row">
                                    <span class="meta-key">
                                        {fieldDef
                                            ? $_(fieldDef.labelKey, { default: fieldDef.fallback })
                                            : $_(`metadata.field.${key}`, { default: formatMetadataKey(key) })}
                                    </span>
                                    <input
                                        class="meta-input"
                                        type="text"
                                        placeholder={fieldDef?.placeholder ?? ""}
                                        bind:value={editStandard[key]}
                                    />
                                </label>
                            {/each}
                        </div>
                    </section>

                    <section class="metadata-section">
                        <h3 class="section-label">{$_("metadata.categoryCustom", { default: "Custom Tags" })}</h3>
                        <div class="edit-grid">
                            {#each editCustom as row, idx}
                                <div class="edit-row custom-edit-row">
                                    <input
                                        class="meta-input custom-key-input"
                                        type="text"
                                        bind:value={row.key}
                                        placeholder="TAG_NAME"
                                    />
                                    <input
                                        class="meta-input"
                                        type="text"
                                        bind:value={row.value}
                                        placeholder={$_("metadata.customValuePlaceholder", { default: "Value" })}
                                    />
                                    <button
                                        type="button"
                                        class="delete-tag-btn"
                                        on:click={() => removeCustomTag(idx)}
                                        aria-label={$_("metadata.removeTag", { default: "Remove tag" })}
                                    >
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
            {:else if activeTab === "properties"}
                <!-- Technical audio properties -->
                <section class="metadata-section">
                    <h3 class="section-label">{$_("metadata.audioProperties", { default: "Audio Properties" })}</h3>
                    <div class="metadata-grid">
                        {#if parsed.tech?.codec || activeTrack.format}
                            <div class="metadata-row">
                                <span class="meta-key">{$_("metadata.format")}</span>
                                <span class="meta-value">{(parsed.tech?.codec || activeTrack.format || "").toUpperCase()}</span>
                            </div>
                        {/if}
                        {#if parsed.tech?.sample_rate}
                            <div class="metadata-row">
                                <span class="meta-key">{$_("metadata.sampleRate", { default: "Sample Rate" })}</span>
                                <span class="meta-value">{formatSampleRate(parsed.tech.sample_rate)} ({parsed.tech.sample_rate.toLocaleString()} Hz)</span>
                            </div>
                        {/if}
                        {#if parsed.tech?.bit_depth}
                            <div class="metadata-row">
                                <span class="meta-key">{$_("metadata.bitDepth", { default: "Bit Depth" })}</span>
                                <span class="meta-value">{formatBitDepth(parsed.tech.bit_depth)}</span>
                            </div>
                        {/if}
                        {#if parsed.tech?.channels}
                            <div class="metadata-row">
                                <span class="meta-key">{$_("metadata.channels", { default: "Channels" })}</span>
                                <span class="meta-value">{formatChannels(parsed.tech.channels)}</span>
                            </div>
                        {/if}
                        {#if activeTrack.bitrate || parsed.tech?.audio_bitrate}
                            <div class="metadata-row">
                                <span class="meta-key">{$_("metadata.bitrate")}</span>
                                <span class="meta-value">{activeTrack.bitrate ?? parsed.tech?.audio_bitrate} kbps</span>
                            </div>
                        {/if}
                        {#if parsed.tech?.overall_bitrate && parsed.tech.overall_bitrate !== (activeTrack.bitrate ?? parsed.tech.audio_bitrate)}
                            <div class="metadata-row">
                                <span class="meta-key">{$_("metadata.overallBitrate", { default: "Overall Bitrate" })}</span>
                                <span class="meta-value">{parsed.tech.overall_bitrate} kbps</span>
                            </div>
                        {/if}
                        {#if activeTrack.duration}
                            <div class="metadata-row">
                                <span class="meta-key">{$_("trackList.duration", { default: "Duration" })}</span>
                                <span class="meta-value">
                                    {Math.floor(activeTrack.duration / 60)}:{String(Math.floor(activeTrack.duration % 60)).padStart(2, "0")} ({activeTrack.duration}s)
                                </span>
                            </div>
                        {/if}
                        {#if parsed.tech?.tag_types && parsed.tech.tag_types.length > 0}
                            <div class="metadata-row">
                                <span class="meta-key">{$_("metadata.tagType", { default: "Tag Format" })}</span>
                                <span class="meta-value">{parsed.tech.tag_types.join(", ")}</span>
                            </div>
                        {/if}
                    </div>
                </section>

                {#if replayGainEntries.length > 0}
                    <section class="metadata-section">
                        <h3 class="section-label">ReplayGain</h3>
                        <div class="metadata-grid">
                            {#each replayGainEntries as rg}
                                <div class="metadata-row">
                                    <span class="meta-key">{rg.label}</span>
                                    <span class="meta-value mono">{rg.value}</span>
                                </div>
                            {/each}
                        </div>
                    </section>
                {/if}

                <section class="metadata-section">
                    <h3 class="section-label">{$_("metadata.fileInfo")}</h3>
                    <div class="metadata-grid">
                        {#if parsed.tech?.file_size}
                            <div class="metadata-row">
                                <span class="meta-key">{$_("metadata.fileSize", { default: "File Size" })}</span>
                                <span class="meta-value">{formatFileSize(parsed.tech.file_size)}</span>
                            </div>
                        {/if}
                        <div class="metadata-row">
                            <span class="meta-key">{$_("metadata.source", { default: "Source" })}</span>
                            <span class="meta-value">{activeTrack.source_type || "local"}</span>
                        </div>
                        {#if activeTrack.date_added}
                            <div class="metadata-row">
                                <span class="meta-key">{$_("trackList.dateAdded")}</span>
                                <span class="meta-value">{new Date(activeTrack.date_added).toLocaleString()}</span>
                            </div>
                        {/if}
                        {#if activeTrack.path}
                            <div class="metadata-row file-path-row">
                                <span class="meta-key">{$_("metadata.path")}</span>
                                <div class="path-value-wrap">
                                    <span class="meta-value path">{activeTrack.path}</span>
                                    <button
                                        type="button"
                                        class="copy-path-btn"
                                        on:click={copyPath}
                                        title={$_("common.copy", { default: "Copy path" })}
                                        aria-label={$_("common.copy", { default: "Copy path" })}
                                    >
                                        <Icon name={copiedPath ? "check" : "copy"} size={14} />
                                    </button>
                                </div>
                            </div>
                        {/if}
                    </div>
                </section>
            {:else if activeTab === "lyrics"}
                <section class="metadata-section">
                    <h3 class="section-label">{$_("metadata.embeddedLyrics")}</h3>
                    {#if editMode}
                        <textarea
                            class="lyrics-editor"
                            rows="14"
                            bind:value={editLyrics}
                            placeholder={$_("metadata.lyricsPlaceholder", { default: "Paste or edit embedded lyrics..." })}
                        ></textarea>
                    {:else if parsed.lyrics}
                        <pre class="lyrics-block">{parsed.lyrics}</pre>
                    {:else}
                        <div class="no-metadata">
                            <span>{$_("metadata.noLyrics", { default: "No embedded lyrics." })}</span>
                        </div>
                    {/if}
                </section>
            {/if}
        </div>

        {#if editMode}
            <footer class="edit-footer">
                {#if isLocalTrack}
                    <label class="write-file-toggle">
                        <input
                            type="checkbox"
                            checked={writeToFile}
                            on:change={handleWriteToFileToggle}
                        />
                        <span>{$_("metadata.writeToFile", { default: "Write changes to audio file" })}</span>
                    </label>
                {:else}
                    <span></span>
                {/if}
                <div class="edit-footer-actions">
                    <button type="button" class="action-btn" on:click={exitEditMode} disabled={savingTags}>
                        {$_("common.cancel", { default: "Cancel" })}
                    </button>
                    <button type="button" class="action-btn primary" on:click={handleSaveEdits} disabled={savingTags}>
                        <Icon name={savingTags ? "loader" : "check"} size={14} />
                        <span>{savingTags ? $_("common.saving", { default: "Saving…" }) : $_("common.save", { default: "Save" })}</span>
                    </button>
                </div>
            </footer>
        {/if}
    </div>
</div>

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
        width: min(720px, 100%);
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
        padding: 1.1rem 1.25rem 0.9rem;
        border-bottom: 1px solid var(--border-color);
        flex-shrink: 0;
        position: relative;
    }

    .cover-thumb {
        width: 58px;
        height: 58px;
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

    .modal-title h2 {
        margin: 0;
        font-size: 1.05rem;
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
        gap: 0.5rem 0.75rem;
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
        line-height: 1.3;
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
        min-width: 32px;
        min-height: 32px;
        display: flex;
        align-items: center;
        justify-content: center;
        align-self: flex-start;
        flex-shrink: 0;
        transition: background var(--transition-fast), color var(--transition-fast);
    }

    .close-btn:hover {
        background: var(--bg-highlight);
        color: var(--text-primary);
    }

    .modal-tabs {
        display: flex;
        gap: 0.25rem;
        padding: 0.45rem 1.25rem 0;
        border-bottom: 1px solid var(--border-color);
        background: var(--bg-elevated);
        flex-shrink: 0;
    }

    .tab-btn {
        display: inline-flex;
        align-items: center;
        gap: 0.4rem;
        padding: 0.5rem 0.85rem;
        background: transparent;
        border: none;
        border-bottom: 2px solid transparent;
        color: var(--text-secondary);
        font-size: 0.82rem;
        font-weight: var(--font-weight-semibold);
        cursor: pointer;
        transition: color var(--transition-fast), border-color var(--transition-fast);
    }

    .tab-btn:hover {
        color: var(--text-primary);
    }

    .tab-btn.active {
        color: var(--text-primary);
        border-bottom-color: var(--accent-primary);
    }

    .tab-count {
        font-size: 0.68rem;
        padding: 0.05rem 0.38rem;
        border-radius: 999px;
        background: var(--bg-surface);
        color: var(--text-subdued);
    }

    .modal-body {
        padding: 0.9rem 1.25rem 1.25rem;
        overflow-y: auto;
        overscroll-behavior: contain;
        display: flex;
        flex-direction: column;
        gap: 1.15rem;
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
        transition: background var(--transition-fast), border-color var(--transition-fast);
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

    .action-btn.primary:hover:not(:disabled) {
        filter: brightness(1.08);
    }

    .edit-banner {
        display: inline-flex;
        align-items: center;
        gap: 0.4rem;
        font-size: 0.8rem;
        font-weight: var(--font-weight-semibold);
        color: var(--accent-primary);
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
        margin: 0.15rem 0 0;
        font-size: 0.76rem;
        color: var(--text-secondary);
    }

    .icon-btn-sm {
        background: transparent;
        border: none;
        color: var(--text-subdued);
        cursor: pointer;
        padding: 4px;
        border-radius: var(--radius-sm);
    }

    .mb-diff-list {
        display: flex;
        flex-direction: column;
        gap: 0.35rem;
        max-height: 210px;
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

    .source-scope-notice {
        display: flex;
        align-items: center;
        gap: 8px;
        padding: 8px 12px;
        margin-bottom: 12px;
        border-radius: 8px;
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        color: var(--text-secondary);
        font-size: 0.78rem;
    }

    .enrich-cover-thumb {
        width: 28px;
        height: 28px;
        border-radius: 4px;
        object-fit: cover;
        flex-shrink: 0;
        border: 1px solid var(--border-color);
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

    .mb-preview-actions {
        display: flex;
        justify-content: flex-end;
        gap: 0.45rem;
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

    .metadata-row {
        display: grid;
        grid-template-columns: minmax(115px, 32%) 1fr;
        align-items: baseline;
        gap: 0.75rem;
        padding: 0.5rem 0.85rem;
        border-bottom: 1px solid var(--border-color);
        transition: background var(--transition-fast);
    }

    .metadata-row:last-child,
    .edit-row:last-child {
        border-bottom: none;
    }

    .metadata-row:hover {
        background: var(--bg-surface);
    }

    .edit-row {
        display: grid;
        grid-template-columns: minmax(115px, 32%) 1fr;
        align-items: center;
        gap: 0.65rem;
        padding: 0.4rem 0.75rem;
        border-bottom: 1px solid var(--border-color);
    }

    .custom-edit-row,
    .custom-add-row {
        grid-template-columns: minmax(110px, 32%) 1fr auto;
    }

    .split-inputs {
        display: grid;
        grid-template-columns: 1fr 1fr;
        gap: 0.45rem;
    }

    .meta-input {
        width: 100%;
        min-width: 0;
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-sm);
        color: var(--text-primary);
        font-size: 0.82rem;
        padding: 0.36rem 0.55rem;
        box-sizing: border-box;
    }

    .meta-input:focus {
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

    .add-tag-btn:disabled {
        opacity: 0.4;
        cursor: not-allowed;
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

    .meta-value.mono {
        font-family: var(--font-mono);
        font-size: 0.78rem;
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

    .file-path-row {
        align-items: center;
    }

    .path-value-wrap {
        display: flex;
        align-items: center;
        gap: 0.5rem;
        min-width: 0;
    }

    .path {
        flex: 1;
        font-family: var(--font-mono);
        font-size: 0.73rem;
        color: var(--text-secondary);
        word-break: break-all;
    }

    .copy-path-btn {
        background: transparent;
        border: 1px solid var(--border-color);
        color: var(--text-secondary);
        border-radius: var(--radius-sm);
        width: 26px;
        height: 26px;
        display: flex;
        align-items: center;
        justify-content: center;
        cursor: pointer;
        flex-shrink: 0;
    }

    .copy-path-btn:hover {
        background: var(--bg-highlight);
        color: var(--text-primary);
    }

    .lyrics-block {
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        padding: 1rem;
        font-size: 0.82rem;
        color: var(--text-secondary);
        line-height: 1.7;
        white-space: pre-wrap;
        user-select: text;
        margin: 0;
    }

    .lyrics-editor {
        width: 100%;
        box-sizing: border-box;
        background: var(--bg-surface);
        border: 1px solid var(--border-color);
        border-radius: var(--radius-md);
        color: var(--text-primary);
        padding: 0.8rem;
        font-family: inherit;
        font-size: 0.84rem;
        line-height: 1.6;
        resize: vertical;
    }

    .lyrics-editor:focus {
        outline: none;
        border-color: var(--accent-primary);
    }

    .no-metadata {
        padding: 1.5rem;
        text-align: center;
        color: var(--text-subdued);
        font-size: 0.85rem;
        background: var(--bg-surface);
        border-radius: var(--radius-md);
        display: flex;
        flex-direction: column;
        align-items: center;
        gap: 0.75rem;
    }

    .no-metadata p {
        margin: 0;
    }

    .edit-footer {
        display: flex;
        flex-wrap: wrap;
        align-items: center;
        justify-content: space-between;
        gap: 0.65rem;
        padding: 0.75rem 1.25rem;
        border-top: 1px solid var(--border-color);
        background: var(--bg-elevated);
        flex-shrink: 0;
    }

    .write-file-toggle {
        display: inline-flex;
        align-items: center;
        gap: 0.45rem;
        font-size: 0.78rem;
        color: var(--text-secondary);
        cursor: pointer;
    }

    .edit-footer-actions {
        display: flex;
        align-items: center;
        gap: 0.45rem;
    }

    /* Mobile layout overrides */
    :global(html.layout-mobile) .modal-header {
        padding: 0.25rem 1rem 0.75rem;
    }

    :global(html.layout-mobile) .modal-tabs {
        padding: 0.25rem 1rem 0;
    }

    :global(html.layout-mobile) .modal-body {
        padding: 0.75rem 1rem 1rem;
    }

    :global(html.layout-mobile) .close-btn {
        width: 44px;
        height: 44px;
        min-width: 44px;
        min-height: 44px;
    }

    :global(html.layout-mobile) .copy-path-btn,
    :global(html.layout-mobile) .delete-tag-btn,
    :global(html.layout-mobile) .add-tag-btn {
        width: 40px;
        height: 40px;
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

    :global(html.layout-mobile) .edit-footer {
        padding: 0.75rem 1rem;
    }
</style>
