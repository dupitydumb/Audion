<!--
    LyricsView.svelte

    the actual lyrics rendering core: word/syllable-level sync, background
    vocals, opposite-turn (featured artist) alignment, the legacy/dynamic
    alignment toggle, section labels, proximity blur/scale grading, and
    smooth auto-scroll

    what this component does not own, on purpose (callers differ here):
      1) chrome: background, borders, header, source picker, footer
                 callers wrap this in whatever chrome (or none) fits their context
      2) Loading / error / no lyrics states
        each caller's fallback UI is different
        callers check $lyricsData themselves and only render <LyricsView> when there's data to show

    sizing is intentionally not a hardcoded prop/variant
    callers set css custom properties on whatever element wraps <LyricsView>
    (or pass them straight through via the 'style' prop below

    props:
    1) transparent    : skip the content padding/mask meant for a panel sitting inside a card
    2) reducedMotion   : disable transform/transition heavy effects
                          (proximity blur/scale, active line scale, section
                          label beams, switching mode animation
    3) style           : forwarded as is onto the root element; the
                          intended way for a caller to set sizing custom
                          properties
-->
<script lang="ts">
    import { onMount, onDestroy, tick } from "svelte";
    import {
        lyricsData,
        activeLine,
        activeLines,
        wordSyncState,
        getLineSyncState,
        lyricsRenderMode,
        lyricsAlignment,
        lyricsRomanizationEnabled,
        lyricsRomanizedLines,
        lyricsScriptInfo,
        type LineSyncState,
    } from "$lib/stores/lyrics";
    import type { WordTiming, SyllableTiming } from "$lib/lyrics";
    import { currentTime, duration, seek, isPlaying, acquireHighFreqClock } from "$lib/stores/player";
    import { isBackgroundFrozen } from "$lib/stores/offstage";

    export let transparent = false;
    export let reducedMotion = false;
    export let paused = false;
    export let style = "";

    let releaseHighFreqClock: (() => void) | null = null;
    $: {
        const needsHighFreq = !paused && !isUnsynced && !$isBackgroundFrozen;
        if (needsHighFreq && !releaseHighFreqClock) {
            releaseHighFreqClock = acquireHighFreqClock();
        } else if (!needsHighFreq && releaseHighFreqClock) {
            releaseHighFreqClock();
            releaseHighFreqClock = null;
        }
    }

    // -------------------------------------------------------------------------
    // unsynced detection (no timestamps at all => suppress active/scroll/blur)
    // -------------------------------------------------------------------------

    $: hasLineSync = !!$lyricsData
        && !$lyricsData.hasWordSync
        && !$lyricsData.hasSyllableSync
        && $lyricsData.lines.some(l => l.time > 0);

    $: isUnsynced = !!$lyricsData && (
        (($lyricsData.source as string) === 'embedded' && !($lyricsData as any).synced)
        || (!$lyricsData.hasWordSync && !$lyricsData.hasSyllableSync && !hasLineSync)
    );

    // -------------------------------------------------------------------------
    // smooth scroll & auto-scroll grace period (3.5s suspension on user touch/scroll)
    // -------------------------------------------------------------------------

    let lyricsContainer: HTMLDivElement;
    let lineElements: HTMLDivElement[] = [];
    let scrollAnimationId: number | null = null;
    let scrollVelocity = 0;
    let scrollTarget = 0;
    let lastScrollFrameTime = 0;
    let prevActiveLine = -1;

    const AUTO_SCROLL_GRACE_MS = 3500;
    let gracePeriodTimeout: ReturnType<typeof setTimeout> | null = null;
    let isAutoScrollSuspended = false;

    let resizeObserver: ResizeObserver | null = null;
    let lastObservedHeight = 0;

    let lastLyricsDataRef: typeof $lyricsData = null;
    $: if ($lyricsData !== lastLyricsDataRef) {
        lastLyricsDataRef = $lyricsData;
        prevActiveLine = -1;
    }

    let prevRomanizedActive = false;
    $: {
        const nowRomanized =
            $lyricsRomanizationEnabled &&
            $lyricsScriptInfo.canRomanize &&
            $lyricsRomanizedLines.length > 0;
        if (nowRomanized !== prevRomanizedActive) {
            prevRomanizedActive = nowRomanized;
            if (!isUnsynced && !isAutoScrollSuspended && $activeLine >= 0 && lyricsContainer) {
                tick().then(() => smoothScrollToActive(false));
            }
        }
    }

    $: if (
        !isUnsynced &&
        $activeLine >= 0 &&
        lineElements[$activeLine] &&
        lyricsContainer &&
        lyricsContainer.clientHeight > 0 &&
        $activeLine !== prevActiveLine
    ) {
        const isFirstSync = prevActiveLine === -1;
        prevActiveLine = $activeLine;
        if (!isAutoScrollSuspended) {
            smoothScrollToActive(isFirstSync);
        }
    }

    function computeActiveTargetScroll(targetLine: number): number | null {
        if (!lyricsContainer) return null;
        const element = lineElements[targetLine];
        if (!element) return null;
        const containerHeight = lyricsContainer.clientHeight;
        if (containerHeight <= 0) return null;

        const containerRect = lyricsContainer.getBoundingClientRect();
        const elRect = element.getBoundingClientRect();
        const rawTarget =
            lyricsContainer.scrollTop +
            (elRect.top - containerRect.top) -
            (containerHeight - elRect.height) / 2;
        return Math.max(0, rawTarget);
    }

    function smoothScrollToActive(instant = false) {
        if (!lyricsContainer) return;
        const targetLine = prevActiveLine >= 0 ? prevActiveLine : $activeLine;
        if (targetLine < 0) return;

        const targetScroll = computeActiveTargetScroll(targetLine);
        if (targetScroll === null) return;

        const prefersReduced =
            reducedMotion ||
            (typeof window !== "undefined" &&
                window.matchMedia?.("(prefers-reduced-motion: reduce)").matches);

        if (instant || prefersReduced) {
            if (scrollAnimationId) {
                cancelAnimationFrame(scrollAnimationId);
                scrollAnimationId = null;
            }
            scrollVelocity = 0;
            scrollTarget = targetScroll;
            lyricsContainer.scrollTop = targetScroll;
            return;
        }

        // Retarget in-flight spring seamlessly without resetting velocity
        scrollTarget = targetScroll;
        if (scrollAnimationId !== null) return;

        lastScrollFrameTime = performance.now();
        const stiffness = 140;
        const damping = 24;

        function step(now: number) {
            if (!lyricsContainer || isAutoScrollSuspended) {
                scrollAnimationId = null;
                scrollVelocity = 0;
                return;
            }
            const dt = Math.min((now - lastScrollFrameTime) / 1000, 0.032);
            lastScrollFrameTime = now;

            const current = lyricsContainer.scrollTop;
            const displacement = current - scrollTarget;
            const acc = -stiffness * displacement - damping * scrollVelocity;
            scrollVelocity += acc * dt;
            const next = current + scrollVelocity * dt;

            if (Math.abs(scrollTarget - next) < 0.6 && Math.abs(scrollVelocity) < 8) {
                lyricsContainer.scrollTop = scrollTarget;
                scrollVelocity = 0;
                scrollAnimationId = null;
                return;
            }

            lyricsContainer.scrollTop = next;
            scrollAnimationId = requestAnimationFrame(step);
        }

        scrollAnimationId = requestAnimationFrame(step);
    }

    onMount(async () => {
        await tick();
        if (!isUnsynced && $activeLine >= 0 && lyricsContainer) {
            prevActiveLine = $activeLine;
            smoothScrollToActive(true);
            requestAnimationFrame(() => smoothScrollToActive(true));
        }
        if (typeof ResizeObserver !== "undefined" && lyricsContainer) {
            lastObservedHeight = lyricsContainer.clientHeight;
            resizeObserver = new ResizeObserver((entries) => {
                const h = entries[0]?.contentRect.height ?? 0;
                if (lastObservedHeight <= 0 && h > 0 && !isUnsynced && $activeLine >= 0 && !isAutoScrollSuspended) {
                    prevActiveLine = $activeLine;
                    smoothScrollToActive(true);
                }
                lastObservedHeight = h;
            });
            resizeObserver.observe(lyricsContainer);
        }
    });

    function handleUserScrollOrTouch() {
        if (scrollAnimationId) {
            cancelAnimationFrame(scrollAnimationId);
            scrollAnimationId = null;
        }
        isAutoScrollSuspended = true;
        if (gracePeriodTimeout) {
            clearTimeout(gracePeriodTimeout);
        }
        gracePeriodTimeout = setTimeout(() => {
            isAutoScrollSuspended = false;
            gracePeriodTimeout = null;
            // Resume auto-scroll smoothly without jumping
            if (!isUnsynced && $activeLine >= 0 && lineElements[$activeLine] && lyricsContainer) {
                smoothScrollToActive();
            }
        }, AUTO_SCROLL_GRACE_MS);
    }

    // -------------------------------------------------------------------------
    // Drift-compensating catch-up clock for word-synced lyrics sweep
    // (measures delta between audio time and lyric timestamp to smoothly
    // compensate for timer jitter)
    // -------------------------------------------------------------------------

    let catchUpClockTime = 0;
    let lastClockRafTime: number | null = null;
    let clockRafId: number | null = null;
    let activeLineElement: HTMLDivElement | null = null;

    $: hasWordOrSyllableSync = !!$lyricsData && ($lyricsData.hasWordSync || $lyricsData.hasSyllableSync);

    // Audio time update handler: detect major jumps vs small timer jitter
    $: onAudioTimeChange($currentTime, $isPlaying);

    function onAudioTimeChange(audioTime: number, playing: boolean) {
        if (!playing) {
            catchUpClockTime = audioTime;
            lastClockRafTime = null;
            return;
        }
        // If drift is substantial (> 250ms, e.g. seek or track switch), hard snap
        const drift = Math.abs(audioTime - catchUpClockTime);
        if (drift > 0.25 || lastClockRafTime === null) {
            catchUpClockTime = audioTime;
        }
    }

    let lastSweepApplyTime = 0;
    let lastWordProgStr = "";
    let lastSylProgStr = "";

    $: if (hasWordOrSyllableSync && $isPlaying && !reducedMotion && !$isBackgroundFrozen && !paused) {
        startCatchUpClock();
    } else {
        stopCatchUpClock();
    }

    function startCatchUpClock() {
        if (clockRafId !== null) return;
        lastClockRafTime = null;
        clockRafId = requestAnimationFrame(tickCatchUpClock);
    }

    function stopCatchUpClock() {
        if (clockRafId !== null) {
            cancelAnimationFrame(clockRafId);
            clockRafId = null;
        }
        lastClockRafTime = null;
        lastSweepApplyTime = 0;
        lastWordProgStr = "";
        lastSylProgStr = "";
        if (activeLineElement) {
            activeLineElement.style.removeProperty('--smooth-word-progress');
            activeLineElement.style.removeProperty('--smooth-syl-progress');
            activeLineElement.style.removeProperty('--smooth-bg-word-progress');
            activeLineElement.style.removeProperty('--smooth-bg-syl-progress');
        }
    }

    function tickCatchUpClock(now: number) {
        clockRafId = null;
        if (!$isPlaying || !hasWordOrSyllableSync || $isBackgroundFrozen || paused) return;

        if (lastClockRafTime !== null) {
            // Delta time since last frame in seconds (clamped to 100ms max to prevent jumps)
            const dt = Math.min((now - lastClockRafTime) / 1000, 0.1);

            // Advance local playhead clock
            catchUpClockTime += dt;

            // Measure drift between player audio time and internal sweep clock
            const audioTime = $currentTime;
            const delta = audioTime - catchUpClockTime;

            // Drift compensation: gently steer clock towards audio time
            if (Math.abs(delta) > 0.3) {
                catchUpClockTime = audioTime;
            } else {
                catchUpClockTime += delta * Math.min(1, dt * 5.0);
            }
        }
        lastClockRafTime = now;

        // Cap DOM style invalidations to ~30fps — visually smooth for word sweeps while halving GPU text repaints
        if (now - lastSweepApplyTime >= 32) {
            lastSweepApplyTime = now;
            applyWordSweep(catchUpClockTime);
        }

        clockRafId = requestAnimationFrame(tickCatchUpClock);
    }

    function applyWordSweep(time: number) {
        const curActive = $activeLine;
        if (curActive < 0 || !lineElements[curActive] || !$lyricsData) return;

        const line = $lyricsData.lines[curActive];
        if (!line) return;

        const lineEl = lineElements[curActive];
        if (activeLineElement && activeLineElement !== lineEl) {
            activeLineElement.style.removeProperty('--smooth-word-progress');
            activeLineElement.style.removeProperty('--smooth-syl-progress');
            activeLineElement.style.removeProperty('--smooth-bg-word-progress');
            activeLineElement.style.removeProperty('--smooth-bg-syl-progress');
            lastWordProgStr = "";
            lastSylProgStr = "";
        }
        activeLineElement = lineEl;

        // Primary words sweep
        if (line.words && line.words.length > 0) {
            let activeWord: WordTiming | null = null;
            for (let i = 0; i < line.words.length; i++) {
                const w = line.words[i];
                if (time >= w.time && time <= w.endTime) {
                    activeWord = w;
                    break;
                }
                if (time >= w.time) {
                    const next = line.words[i + 1];
                    if (!next || time < next.time) activeWord = w;
                }
            }

            if (activeWord) {
                const wordDur = activeWord.endTime - activeWord.time;
                const wordProg = wordDur > 0
                    ? Math.min(100, Math.max(0, ((time - activeWord.time) / wordDur) * 100))
                    : 100;
                const wordProgStr = `${(Math.round(wordProg * 2) / 2).toFixed(1)}%`;
                if (wordProgStr !== lastWordProgStr) {
                    lastWordProgStr = wordProgStr;
                    lineEl.style.setProperty('--smooth-word-progress', wordProgStr);
                }

                if (activeWord.is_split && activeWord.syllables && activeWord.syllables.length > 0) {
                    let activeSyl: SyllableTiming | null = null;
                    for (let s = 0; s < activeWord.syllables.length; s++) {
                        const syl = activeWord.syllables[s];
                        if (time >= syl.time && time <= syl.end_time) {
                            activeSyl = syl;
                            break;
                        }
                        if (time >= syl.time) {
                            const next = activeWord.syllables[s + 1];
                            if (!next || time < next.time) activeSyl = syl;
                        }
                    }
                    if (activeSyl) {
                        const sylDur = activeSyl.end_time - activeSyl.time;
                        const sylProg = sylDur > 0
                            ? Math.min(100, Math.max(0, ((time - activeSyl.time) / sylDur) * 100))
                            : 100;
                        const sylProgStr = `${(Math.round(sylProg * 2) / 2).toFixed(1)}%`;
                        if (sylProgStr !== lastSylProgStr) {
                            lastSylProgStr = sylProgStr;
                            lineEl.style.setProperty('--smooth-syl-progress', sylProgStr);
                        }
                    }
                }
            }
        }

        // Background words sweep
        if (line.background_words && line.background_words.length > 0) {
            let bgWord: WordTiming | null = null;
            for (let i = 0; i < line.background_words.length; i++) {
                const bw = line.background_words[i];
                if (time >= bw.time && time <= bw.endTime) {
                    bgWord = bw;
                    break;
                }
                if (time >= bw.time) {
                    const next = line.background_words[i + 1];
                    if (!next || time < next.time) bgWord = bw;
                }
            }

            if (bgWord) {
                const bgDur = bgWord.endTime - bgWord.time;
                const bgProg = bgDur > 0
                    ? Math.min(100, Math.max(0, ((time - bgWord.time) / bgDur) * 100))
                    : 100;
                lineEl.style.setProperty('--smooth-bg-word-progress', `${bgProg.toFixed(2)}%`);

                if (bgWord.is_split && bgWord.syllables && bgWord.syllables.length > 0) {
                    let bgSyl: SyllableTiming | null = null;
                    for (let s = 0; s < bgWord.syllables.length; s++) {
                        const bsyl = bgWord.syllables[s];
                        if (time >= bsyl.time && time <= bsyl.end_time) {
                            bgSyl = bsyl;
                            break;
                        }
                        if (time >= bsyl.time) {
                            const next = bgWord.syllables[s + 1];
                            if (!next || time < next.time) bgSyl = bsyl;
                        }
                    }
                    if (bgSyl) {
                        const bsylDur = bgSyl.end_time - bgSyl.time;
                        const bsylProg = bsylDur > 0
                            ? Math.min(100, Math.max(0, ((time - bgSyl.time) / bsylDur) * 100))
                            : 100;
                        lineEl.style.setProperty('--smooth-bg-syl-progress', `${bsylProg.toFixed(2)}%`);
                    }
                }
            }
        }
    }

    // -------------------------------------------------------------------------
    // legacy/dynamic mode switch transition window
    // -------------------------------------------------------------------------
    /*
     * .primary-words/.bg-vocal only get transition+will-change while this is true
     * that is , only during the transition window
     * wasteful to leave on all the lines, all the time
     * the window is closed again right after the CSS transition duration elapses
     */
    let isSwitchingMode = false;
    let prevRenderMode = $lyricsRenderMode;
    let switchModeTimeout: ReturnType<typeof setTimeout> | null = null;

    $: if ($lyricsRenderMode !== prevRenderMode) {
        prevRenderMode = $lyricsRenderMode;
        if (!reducedMotion) {
            isSwitchingMode = true;
            if (switchModeTimeout) clearTimeout(switchModeTimeout);
            // Matches the 1s transition-duration below, plus a small buffer.
            switchModeTimeout = setTimeout(() => { isSwitchingMode = false; }, 1050);
        }
    }

    onDestroy(() => {
        if (releaseHighFreqClock) {
            releaseHighFreqClock();
            releaseHighFreqClock = null;
        }
        if (switchModeTimeout) clearTimeout(switchModeTimeout);
        if (gracePeriodTimeout) clearTimeout(gracePeriodTimeout);
        if (scrollAnimationId) cancelAnimationFrame(scrollAnimationId);
        if (resizeObserver) {
            resizeObserver.disconnect();
            resizeObserver = null;
        }
        stopCatchUpClock();
    });

    // -------------------------------------------------------------------------
    // word / syllable progress helpers
    // -------------------------------------------------------------------------

    /** word state for the active line only */
    function getWordState(wordIdx: number, activeWordIdx: number): string {
        if (wordIdx < activeWordIdx)  return 'past';
        if (wordIdx === activeWordIdx) return 'highlighted';
        return 'future';
    }

    /** Background word state for a given line's sync state. */
    function getBgWordState(wordIdx: number, ws: LineSyncState): string {
        if (wordIdx < ws.bgActiveWordIdx)   return 'past';
        if (wordIdx === ws.bgActiveWordIdx) return 'highlighted';
        return 'future';
    }

    // -------------------------------------------------------------------------
    // seeking
    // -------------------------------------------------------------------------

    function handleLineClick(lineTime: number) {
        // User explicitly tapped to jump: end grace suspension immediately
        if (gracePeriodTimeout) {
            clearTimeout(gracePeriodTimeout);
            gracePeriodTimeout = null;
        }
        isAutoScrollSuspended = false;
        const dur = $duration;
        if (dur && dur > 0) seek(Math.max(0, Math.min(1, lineTime / dur)));
    }

    function handleWordClick(e: MouseEvent | KeyboardEvent, targetTime: number) {
        e.stopPropagation();
        if (gracePeriodTimeout) {
            clearTimeout(gracePeriodTimeout);
            gracePeriodTimeout = null;
        }
        isAutoScrollSuspended = false;
        const dur = $duration;
        if (dur && dur > 0 && typeof targetTime === "number" && !isNaN(targetTime)) {
            seek(Math.max(0, Math.min(1, targetTime / dur)));
        }
    }

    // -------------------------------------------------------------------------
    // section labels
    // -------------------------------------------------------------------------

    /**
     * whether the section starting at line index i is the one currently playing
     * this stays true for the whole block and hence does the beam
     */
    function isSectionActive(i: number, lines: NonNullable<typeof $lyricsData>["lines"]): boolean {
        const start = lines[i].time;
        if ($currentTime < start) return false;
        for (let j = i + 1; j < lines.length; j++) {
            if (lines[j].structure !== lines[i].structure) {
                return $currentTime < lines[j].time;
            }
        }
        return true;
    }
</script>

{#if $lyricsData && $lyricsData.lines.length > 0}
    <div
        class="lyrics-content"
        class:transparent
        class:unsynced={isUnsynced}
        class:reduced-motion={reducedMotion}
        bind:this={lyricsContainer}
        on:wheel={handleUserScrollOrTouch}
        on:touchstart={handleUserScrollOrTouch}
        on:touchmove={handleUserScrollOrTouch}
        on:pointerdown={handleUserScrollOrTouch}
        {style}
    >
        <div class="lyrics-lines" class:unsynced={isUnsynced} class:mode-dynamic={$lyricsRenderMode === 'dynamic'} class:switching-mode={isSwitchingMode}>
            {#each $lyricsData.lines as line, i}
                {@const isActive    = $activeLines.includes(i)}
                {@const distance = Math.abs(i - $activeLine)}
                {@const clampedDist = isActive ? 0 : Math.min(distance, 6)}
                {@const ws = getLineSyncState($wordSyncState, i)}
                {@const hasPrimary  = !!(line.words && line.words.length > 0)}
                {@const hasBgWords   = !!(line.background_words && line.background_words.length > 0)}
                {@const hasBgContent = hasBgWords || !!(line.background_text)}
                {@const romanLine = ($lyricsRomanizationEnabled && $lyricsScriptInfo.canRomanize) ? $lyricsRomanizedLines[i] : undefined}

                <!--
                    section label = rendered above the first line of each new section
                -->
                {#if line.structure && (i === 0 || line.structure !== $lyricsData.lines[i - 1].structure)}
                    <div
                        class="section-label-row"
                        class:label-active={!isUnsynced && $lyricsRenderMode === 'dynamic' && isSectionActive(i, $lyricsData.lines)}
                        aria-hidden="true"
                    >
                        <span class="label-beam label-beam-left"></span>
                        <span class="section-label">{line.structure}</span>
                        <span class="label-beam label-beam-right"></span>
                    </div>
                {/if}

                <div
                    class="lyric-line"
                    class:active={!isUnsynced && isActive}
                    class:past={!isUnsynced && !isActive && (line.endTime !== undefined ? line.endTime <= $currentTime : i < $activeLine)}
                    class:near={!isUnsynced && !isActive && distance === 1}
                    class:mid={!isUnsynced && !isActive && distance === 2}
                    class:far={!isUnsynced && !isActive && distance >= 3}
                    class:opposite={!!line.opposite_turn && !line.is_background}
                    class:opposite-bg={!!line.opposite_turn && !!line.is_background}
                    class:background-line={!line.opposite_turn && !!line.is_background}
                    class:dyn-left={$lyricsRenderMode === 'dynamic' && !line.opposite_turn && $lyricsAlignment.line[i] === 'left'}
                    class:word-sync={hasPrimary && isActive}
                    style="--line-distance: {clampedDist};"
                    bind:this={lineElements[i]}
                    on:click={() => handleLineClick(line.time)}
                    on:keydown={(e) =>
                        e.key === "Enter" && handleLineClick(line.time)}
                    role="button"
                    tabindex="0"
                >
                    <!--
                        primary vocal
                        word spans are only rendered on the active line
                        past and future lines fall through to plain text

                        three paths on the active line:
                          1) split word   => individual .lyric-syllable spans
                          2) whole word   => single .lyric-word span with state class
                          3) no word data => plain text
                    -->
                    <span class="primary-words">
                        {#if hasPrimary && isActive && line.words}
                            {#each line.words as word, wIdx}
                                {@const wState = getWordState(wIdx, ws.activeWordIdx)}
                                {#if word.is_split && word.syllables && word.syllables.length > 0}
                                    <span class="lyric-word split-word"
                                        >{#each word.syllables as syl, sIdx
                                            }<span
                                                class="lyric-syllable interactive-seek"
                                                class:past={wState === 'past' || (wState === 'highlighted' && sIdx < ws.activeSyllableIdx)}
                                                class:highlighted={wState === 'highlighted' && sIdx === ws.activeSyllableIdx}
                                                style={wState === 'highlighted' && sIdx === ws.activeSyllableIdx ? `--syl-progress: ${ws.syllableProgress}%` : ''}
                                                on:click={(e) => handleWordClick(e, syl.time)}
                                                role="button"
                                                tabindex="0"
                                                on:keydown={(e) => e.key === "Enter" && handleWordClick(e, syl.time)}
                                                title="{syl.text}"
                                            >{syl.text}</span
                                            >{/each}</span
                                    >{#if wIdx < line.words.length - 1}{" "}{/if}
                                {:else}
                                    <span
                                        class="lyric-word interactive-seek {wState}"
                                        style={wState === 'highlighted' ? `--word-progress: ${ws.wordProgress}%` : ''}
                                        on:click={(e) => handleWordClick(e, word.time)}
                                        role="button"
                                        tabindex="0"
                                        on:keydown={(e) => e.key === "Enter" && handleWordClick(e, word.time)}
                                        title="{word.word}"
                                    >{word.word}</span>{#if wIdx < line.words.length - 1}{" "}{/if}
                                {/if}
                            {/each}
                        {:else}
                            {line.text}
                        {/if}
                    </span>

                    {#if romanLine?.text}
                        <span class="lyric-romanized" lang={$lyricsScriptInfo.primaryLang ?? 'Latn'}>{romanLine.text}</span>
                    {/if}

                    <!--
                        background vocal overlay
                        rendered when this line carries simultaneous BG words
                        word spans only on the active line
                        non active lines render background_text as plain text
                    -->
                    {#if hasBgContent}
                        <span class="bg-vocal" aria-label="background vocals">
                            {#if isActive && line.background_words && line.background_words.length > 0}
                                {#each line.background_words as bgWord, bgIdx}
                                    {@const bgState = getBgWordState(bgIdx, ws)}
                                    {#if bgWord.is_split && bgWord.syllables && bgWord.syllables.length > 0}
                                        <span class="lyric-word split-word"
                                            >{#each bgWord.syllables as syl, sIdx
                                                }<span
                                                    class="lyric-syllable interactive-seek"
                                                    class:past={bgState === 'past' || (bgState === 'highlighted' && sIdx < ws.bgActiveSyllableIdx)}
                                                    class:highlighted={bgState === 'highlighted' && sIdx === ws.bgActiveSyllableIdx}
                                                    style={bgState === 'highlighted' && sIdx === ws.bgActiveSyllableIdx ? `--syl-progress: ${ws.bgSyllableProgress}%` : ''}
                                                    on:click={(e) => handleWordClick(e, syl.time)}
                                                    role="button"
                                                    tabindex="0"
                                                    on:keydown={(e) => e.key === "Enter" && handleWordClick(e, syl.time)}
                                                    title="{syl.text}"
                                                >{syl.text}</span
                                                >{/each}</span
                                        >{#if bgIdx < line.background_words.length - 1}{" "}{/if}
                                    {:else}
                                        <span
                                            class="lyric-word interactive-seek {bgState}"
                                            style={bgState === 'highlighted' ? `--word-progress: ${ws.bgWordProgress}%` : ''}
                                            on:click={(e) => handleWordClick(e, bgWord.time)}
                                            role="button"
                                            tabindex="0"
                                            on:keydown={(e) => e.key === "Enter" && handleWordClick(e, bgWord.time)}
                                            title="{bgWord.word}"
                                        >{bgWord.word}</span>{#if bgIdx < line.background_words.length - 1}{" "}{/if}
                                    {/if}
                                {/each}
                            {:else}
                                {line.background_text}
                            {/if}
                        </span>
                        {#if romanLine?.backgroundText}
                            <span class="lyric-romanized bg-romanized" lang={$lyricsScriptInfo.primaryLang ?? 'Latn'}>{romanLine.backgroundText}</span>
                        {/if}
                    {/if}
                </div>
            {/each}
        </div>
    </div>
{/if}

<style>
    /* ------------------------------------------------------------------ */
    /* content area                                                         */
    /* ------------------------------------------------------------------ */
    /*
     * all sizing below reads CSS custom properties with defaults matching LyricsPanel's original look
     * callers override by setting these on
     * whatever wraps <LyricsView> (or via the 'style' prop)
     */
    .lyrics-content {
        position: relative;
        flex: 1;
        min-height: 0;
        font-family: var(--font-lyrics, var(--font-ui));
        overflow-y: auto;
        overflow-anchor: none;
        touch-action: pan-y;
        -webkit-overflow-scrolling: touch;
        overscroll-behavior-y: contain;
        padding: var(--lyrics-content-padding, var(--spacing-xl) var(--spacing-md));
        mask-image: linear-gradient(
            to bottom,
            transparent 0%,
            black 14%,
            black 86%,
            transparent 100%
        );
        -webkit-mask-image: linear-gradient(
            to bottom, transparent 0%, black 14%, black 86%, transparent 100%
        );
    }

    /* transparent: fullscreen contexts already sit over their own backdrop
     * (MeshGradientBg etc.) */
    .lyrics-content.transparent {
        padding: var(--lyrics-content-padding, 0);
        scrollbar-width: none;
        -ms-overflow-style: none;
    }

    .lyrics-content.transparent::-webkit-scrollbar {
        display: none;
    }

    /* unsynced embedded lyrics => no mask fade, starts at top */
    .lyrics-content.unsynced {
        mask-image: none;
        -webkit-mask-image: none;
    }

    /* reducedMotion: skip mask-image */
    .lyrics-content.reduced-motion {
        mask-image: none;
        -webkit-mask-image: none;
    }

    /* unsynced: no bottom padding (no centering needed), lines fully visible */
    .lyrics-lines.unsynced {
        padding-bottom: var(--spacing-lg);
    }

    /* all lines in unsynced mode: full opacity, no blur, no scale, active color */
    .lyrics-lines.unsynced .lyric-line {
        color: var(--text-primary);
        opacity: 1;
        filter: none;
        transform: none;
        cursor: default;
    }
    .lyrics-lines.unsynced .lyric-line:hover {
        color: var(--text-primary);
        filter: none;
        opacity: 1;
    }

    /* ------------------------------------------------------------------ */
    /* section label  (verse, bridge , chorus etc)                   */
    /* ------------------------------------------------------------------ */
    .section-label-row {
        display: flex;
        align-items: center;
        justify-content: center;
        gap: 10px;
        padding: 16px 0 4px;
        user-select: none;
        pointer-events: none;
    }

    .section-label {
        font-size: 0.65rem;
        font-weight: var(--font-weight-bold);
        letter-spacing: 0.08em;
        text-transform: uppercase;
        color: var(--text-subdued);
        opacity: 0.5;
        white-space: nowrap;
        transform: scale(1);
        transition:
            transform 0.45s cubic-bezier(0.175, 0.885, 0.32, 1.275),
            opacity 0.4s ease,
            color 0.4s ease,
            text-shadow 0.4s ease;
    }
    .reduced-motion .section-label { transition: none; }

    .label-beam {
        flex: 1 1 auto;
        max-width: var(--label-beam-max-width, 140px);
        height: 3px;
        /* only the section currently playing should
           show a beam */
        opacity: 0;
        transform: scaleX(0);
        transition:
            transform 0.6s cubic-bezier(0.16, 1, 0.3, 1),
            opacity 0.5s ease;
    }
    .reduced-motion .label-beam { transition: none; }
    .label-beam-left {
        transform-origin: right center;
        /* rectangular blade with the outer tip pointed */
        clip-path: polygon(
            100% 0%,
            100% 100%,
            12% 100%,
            0% 50%,
            12% 0%
        );
        background: linear-gradient(
            to left,
            var(--text-secondary) 0%,
            var(--text-subdued) 35%,
            var(--text-subdued) 65%,
            transparent 100%
        );
    }
    .label-beam-right {
        transform-origin: left center;
        clip-path: polygon(
            0% 0%,
            0% 100%,
            88% 100%,
            100% 50%,
            88% 0%
        );
        background: linear-gradient(
            to right,
            var(--text-secondary) 0%,
            var(--text-subdued) 35%,
            var(--text-subdued) 65%,
            transparent 100%
        );
    }

    .section-label-row.label-active .section-label {
        transform: scale(1.15);
        opacity: 0.85;
        color: var(--text-secondary);
    }
    .section-label-row.label-active .label-beam {
        opacity: 0.55;
        transform: scaleX(1);
    }

    :global([data-theme="dark"]) .section-label-row.label-active .section-label {
        text-shadow: 0 0 10px rgba(255, 255, 255, 0.2);
    }
    :global([data-theme="dark"]) .section-label-row.label-active .label-beam {
        filter: drop-shadow(0 0 4px rgba(255, 255, 255, 0.35));
    }

    /* ------------------------------------------------------------------ */
    /* lyric lines                                                          */
    /* ------------------------------------------------------------------ */
    .lyrics-lines {
        display: flex;
        flex-direction: column;
        gap: 2px;
        padding-bottom: 50%;
        padding-top: var(--spacing-lg);
    }

    .lyric-line {
        --line-distance: 6;
        font-size: calc(var(--lyrics-font-size, 1.15rem) * var(--lyrics-scale, 1));
        font-weight: var(--font-weight-bold);
        line-height: 1.6;
        color: var(--lyrics-inactive);
        padding: var(--lyrics-line-padding, 12px 0);
        letter-spacing: -0.01em;
        white-space: pre-wrap;
        overflow-wrap: break-word;
        contain: layout style;
        transition:
            transform 0.5s cubic-bezier(0.175, 0.885, 0.32, 1.275),
            color 0.4s cubic-bezier(0.25, 0.1, 0.25, 1),
            filter 0.45s cubic-bezier(0.25, 0.1, 0.25, 1),
            opacity 0.4s cubic-bezier(0.25, 0.1, 0.25, 1);
        filter: blur(calc(var(--line-distance) * 0.5px));
        opacity: calc(1 - var(--line-distance) * 0.1);
        transform: scale(0.96) translateY(0);
        transform-origin: left center;
        cursor: pointer;
        display: flex;
        flex-direction: column;
        align-items: flex-start;
        gap: 2px;
    }
    :global(html.layout-mobile) .lyric-line,
    :global(html.reduced-effects) .lyric-line {
        transition:
            transform 0.45s cubic-bezier(0.22, 1, 0.36, 1),
            opacity 0.35s cubic-bezier(0.25, 0.1, 0.25, 1),
            color 0.35s cubic-bezier(0.25, 0.1, 0.25, 1);
        filter: none !important;
    }

    .lyric-line:hover { color: var(--text-secondary); filter: blur(0px); opacity: 1; }

    /* reducedMotion: keep color/opacity grading , drop blur/transform/text-shadow */
    .reduced-motion .lyric-line,
    .reduced-motion .lyric-line.near,
    .reduced-motion .lyric-line.mid,
    .reduced-motion .lyric-line.far,
    .reduced-motion .lyric-line.active,
    .reduced-motion .lyric-line.past.near,
    .reduced-motion .lyric-line.past.mid,
    .reduced-motion .lyric-line.past.far {
        transition: color 0.4s ease, opacity 0.4s ease;
        filter: none;
        transform: none;
        text-shadow: none;
    }

    .lyric-line.near { color: var(--lyrics-near);  filter: blur(0.2px);  opacity: 0.88; transform: scale(0.985); }
    .lyric-line.mid  { color: var(--lyrics-mid);   filter: blur(0.7px);  opacity: 0.72; transform: scale(0.965); }
    .lyric-line.far  {
        color: var(--lyrics-far);
        filter: blur(min(2px, calc(var(--line-distance) * 0.32px)));
        opacity: max(0.34, calc(0.64 - var(--line-distance) * 0.045));
        transform: scale(0.95);
    }

    .lyric-line.active {
        color: var(--lyrics-active, var(--text-primary, #ffffff));
        font-size: calc(var(--lyrics-active-font-size, var(--lyrics-font-size, 1.15rem)) * var(--lyrics-scale, 1));
        font-weight: 800;
        filter: blur(0px);
        opacity: 1;
        transform: scale(1.02) translateY(0);
    }

    :global([data-theme="dark"]) .lyric-line.active {
        text-shadow:
            0 0 16px rgba(255, 255, 255, 0.25),
            0 0 32px rgba(255, 255, 255, 0.1);
    }

    :global([data-theme="dark"]) .reduced-motion .lyric-line.active {
        text-shadow: none;
    }

    .lyric-line.past.near { color: var(--lyrics-past-near); opacity: 0.76; filter: blur(0.5px); transform: scale(0.975); }
    .lyric-line.past.mid  { color: var(--lyrics-past-mid);  opacity: 0.58; filter: blur(1px);   transform: scale(0.955); }
    .lyric-line.past.far  { color: var(--lyrics-past-far);  opacity: max(0.24, calc(0.5 - var(--line-distance) * 0.045)); filter: blur(min(2.4px, calc(var(--line-distance) * 0.4px))); transform: scale(0.94); }

    /* ------------------------------------------------------------------ */
    /* opposite turn (secondary vocalist)                       */
    /* ------------------------------------------------------------------ */
    .lyric-line.opposite {
        align-items: flex-end;
        text-align: right;
        transform-origin: right center;
        font-style: italic;
    }

    .lyric-line.opposite-bg {
        align-items: flex-end;
        text-align: right;
        transform-origin: right center;
        font-style: italic;
        font-size: calc(var(--lyrics-font-size, 1.15rem) * 0.91);
        opacity: calc((1 - var(--line-distance) * 0.1) * 0.75);
    }
    .lyric-line.opposite-bg.active { opacity: 0.8; }

    .lyric-line.background-line {
        font-size: 0.85em;
        font-weight: var(--font-weight-semibold);
        opacity: calc((1 - var(--line-distance) * 0.1) * 0.8);
    }
    .lyric-line.background-line.active { opacity: 0.85; }
    .lyric-line.background-line.past   { opacity: calc(0.55 - var(--line-distance) * 0.05); }

    /* ------------------------------------------------------------------ */
    /* dynamic mode  (structure aware alignment)                          */
    /* ------------------------------------------------------------------ */
    .lyrics-lines.mode-dynamic .lyric-line:not(.opposite):not(.opposite-bg) {
        text-align: center;
        transform-origin: center center;
    }
    .lyrics-lines.mode-dynamic .lyric-line:not(.opposite):not(.opposite-bg) .primary-words,
    .lyrics-lines.mode-dynamic .lyric-line:not(.opposite):not(.opposite-bg) .bg-vocal,
    .lyrics-lines.mode-dynamic .lyric-line:not(.opposite):not(.opposite-bg) .lyric-romanized {
        left: 50%;
        transform: translate3d(-50%, 0, 0);
    }
    .lyrics-lines.mode-dynamic .lyric-line.dyn-left:not(.opposite):not(.opposite-bg) {
        text-align: left;
        transform-origin: left center;
    }
    .lyrics-lines.mode-dynamic .lyric-line.dyn-left:not(.opposite):not(.opposite-bg) .primary-words,
    .lyrics-lines.mode-dynamic .lyric-line.dyn-left:not(.opposite):not(.opposite-bg) .bg-vocal,
    .lyrics-lines.mode-dynamic .lyric-line.dyn-left:not(.opposite):not(.opposite-bg) .lyric-romanized {
        left: 0;
        transform: translate3d(0, 0, 0);
    }

    /* ------------------------------------------------------------------ */
    /* word sync => non split words                                          */
    /* ------------------------------------------------------------------ */
    .lyric-word {
        display: inline;
        color: transparent;
        background-clip: text;
        -webkit-background-clip: text;
        -webkit-text-fill-color: transparent;
        transition: text-shadow 0.2s ease;
    }

    .interactive-seek {
        cursor: pointer;
        outline: none;
        user-select: none;
        -webkit-user-select: none;
        -webkit-touch-callout: none;
        -webkit-tap-highlight-color: transparent;
        caret-color: transparent;
    }

    .interactive-seek:hover {
        filter: brightness(1.25);
        text-shadow: 0 0 10px rgba(255, 255, 255, 0.4);
    }

    /* italic overhang fix => italic ink slants past and gets clipped without this */
    .lyric-line.opposite .lyric-word,
    .lyric-line.opposite-bg .lyric-word {
        padding-right: 0.15em;
        margin-right: -0.15em;
        background-size: calc(100% + 0.15em) 100%;
    }

    .lyric-line.word-sync .lyric-word.highlighted {
        background-image: linear-gradient(
            to right,
            var(--lyrics-active, var(--text-primary, #ffffff)) 0%,
            var(--lyrics-active, var(--text-primary, #ffffff)) calc(var(--smooth-word-progress, var(--word-progress, 0%)) - 4%),
            var(--lyrics-inactive)  calc(var(--smooth-word-progress, var(--word-progress, 0%)) + 4%),
            var(--lyrics-inactive)  100%
        );
    }
    :global([data-theme="dark"]) .lyric-line.word-sync .lyric-word.highlighted {
        text-shadow: 0 0 12px rgba(255, 255, 255, 0.15);
    }

    .lyric-line.word-sync .bg-vocal .lyric-word.highlighted {
        background-image: linear-gradient(
            to right,
            var(--lyrics-active, var(--text-primary, #ffffff)) 0%,
            var(--lyrics-active, var(--text-primary, #ffffff)) calc(var(--smooth-bg-word-progress, var(--word-progress, 0%)) - 4%),
            var(--lyrics-inactive)  calc(var(--smooth-bg-word-progress, var(--word-progress, 0%)) + 4%),
            var(--lyrics-inactive)  100%
        );
    }

    .lyric-line.word-sync .lyric-word.past {
        background-image: linear-gradient(
            to right, var(--lyrics-active, var(--text-primary, #ffffff)) 0%, var(--lyrics-active, var(--text-primary, #ffffff)) 100%
        );
    }

    .lyric-line.word-sync .lyric-word.future {
        background-image: linear-gradient(
            to right,
            var(--lyrics-active-future, var(--lyrics-inactive)) 0%,
            var(--lyrics-active-future, var(--lyrics-inactive)) 100%
        );
    }

    /* ------------------------------------------------------------------ */
    /* syllable sync => split words                                          */
    /* ------------------------------------------------------------------ */
    .lyric-word.split-word {
        background: none;
        -webkit-text-fill-color: inherit;
        color: inherit;
        transition: none;
        display: inline;
    }

    .lyric-syllable {
        display: inline;
        color: transparent;
        background-clip: text;
        -webkit-background-clip: text;
        -webkit-text-fill-color: transparent;
    }

    .lyric-line.opposite .lyric-syllable,
    .lyric-line.opposite-bg .lyric-syllable {
        padding-right: 0.15em;
        margin-right: -0.15em;
        background-size: calc(100% + 0.15em) 100%;
    }

    .lyric-line.word-sync .lyric-syllable.highlighted {
        background-image: linear-gradient(
            to right,
            var(--lyrics-active, var(--text-primary, #ffffff)) 0%,
            var(--lyrics-active, var(--text-primary, #ffffff)) calc(var(--smooth-syl-progress, var(--syl-progress, 0%)) - 4%),
            var(--lyrics-inactive)  calc(var(--smooth-syl-progress, var(--syl-progress, 0%)) + 4%),
            var(--lyrics-inactive)  100%
        );
    }

    .lyric-line.word-sync .bg-vocal .lyric-syllable.highlighted {
        background-image: linear-gradient(
            to right,
            var(--lyrics-active, var(--text-primary, #ffffff)) 0%,
            var(--lyrics-active, var(--text-primary, #ffffff)) calc(var(--smooth-bg-syl-progress, var(--syl-progress, 0%)) - 4%),
            var(--lyrics-inactive)  calc(var(--smooth-bg-syl-progress, var(--syl-progress, 0%)) + 4%),
            var(--lyrics-inactive)  100%
        );
    }

    :global([data-theme="dark"]) .lyric-line.word-sync .lyric-syllable.highlighted {
        text-shadow: 0 0 12px rgba(255, 255, 255, 0.15);
    }

    .lyric-line.word-sync .lyric-syllable.past {
        background-image: linear-gradient(
            to right, var(--lyrics-active, var(--text-primary, #ffffff)) 0%, var(--lyrics-active, var(--text-primary, #ffffff)) 100%
        );
    }

    .lyric-line.word-sync .lyric-syllable:not(.past):not(.highlighted) {
        background-image: linear-gradient(
            to right,
            var(--lyrics-active-future, var(--lyrics-inactive)) 0%,
            var(--lyrics-active-future, var(--lyrics-inactive)) 100%
        );
    }

    /* ------------------------------------------------------------------ */
    /* primary words wrapper                                               */
    /* ------------------------------------------------------------------ */
    .primary-words {
        display: block;
        position: relative;
        left: 0;
        transform: translate3d(0, 0, 0);
    }
    .lyrics-lines.switching-mode .primary-words {
        will-change: transform;
        transition: 
                    transform 0.45s cubic-bezier(0.22, 1, 0.36, 1);
    }

    /* ------------------------------------------------------------------ */
    /* background vocal overlay                                            */
    /* ------------------------------------------------------------------ */
    .bg-vocal {
        display: block;
        font-size: 0.78em;
        font-style: italic;
        opacity: 0.55;
        margin-top: 1px;
        letter-spacing: 0;
        font-weight: var(--font-weight-semibold);
        position: relative;
        left: 0;
        transform: translate3d(0, 0, 0);
    }
    .lyrics-lines.switching-mode .bg-vocal {
        will-change: transform;
        transition: 
                    transform 0.45s cubic-bezier(0.22, 1, 0.36, 1);
    }
    .lyric-line.active .bg-vocal { opacity: 0.7; }

    .lyric-romanized {
        display: block;
        font-size: 0.76em;
        font-weight: var(--font-weight-medium, 500);
        line-height: 1.38;
        letter-spacing: 0.01em;
        color: inherit;
        margin-top: 1px;
        position: relative;
        left: 0;
        transform: translate3d(0, 0, 0);
    }
    .lyric-romanized.bg-romanized {
        font-size: 0.7em;
        font-style: italic;
    }
    .lyrics-lines.switching-mode .lyric-romanized {
        will-change: transform;
        transition: transform 0.45s cubic-bezier(0.22, 1, 0.36, 1);
    }
    .lyric-line.active .lyric-romanized,
    .lyrics-lines.unsynced .lyric-line .lyric-romanized {
        color: var(--text-secondary);
        font-weight: var(--font-weight-semibold, 600);
        text-shadow: none;
    }
</style>