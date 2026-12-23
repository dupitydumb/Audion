<script lang="ts">
    import { _ } from "svelte-i18n";

    export let rating: number | null = null;
    export let readonly: boolean = false;
    export let size: number = 15;
    export let compact: boolean = false;
    export let disabled: boolean = false;
    export let onChange: ((next: number | null) => void) | undefined = undefined;

    let hoverStar: number | null = null;

    $: displayRating = hoverStar ?? rating ?? 0;

    function handleSelect(star: number, e: MouseEvent) {
        e.stopPropagation();
        if (readonly || disabled || !onChange) return;
        const next = rating === star ? null : star;
        onChange(next);
    }

    function handleKeydown(star: number, e: KeyboardEvent) {
        if (readonly || disabled || !onChange) return;
        if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            e.stopPropagation();
            onChange(rating === star ? null : star);
        } else if (e.key === "ArrowRight" || e.key === "ArrowUp") {
            e.preventDefault();
            onChange(Math.min(5, (rating ?? 0) + 1));
        } else if (e.key === "ArrowLeft" || e.key === "ArrowDown") {
            e.preventDefault();
            const prev = (rating ?? 1) - 1;
            onChange(prev <= 0 ? null : prev);
        } else if (e.key === "Backspace" || e.key === "Delete" || e.key === "0") {
            e.preventDefault();
            onChange(null);
        }
    }
</script>

<div
    class="star-rating"
    class:readonly
    class:compact
    class:disabled
    role={readonly ? "img" : "group"}
    aria-label={rating
        ? $_("metadata.ratingValue", {
              values: { rating },
              default: `Rated ${rating} out of 5 stars`,
          })
        : $_("metadata.unrated", { default: "Unrated" })}
    on:mouseleave={() => (hoverStar = null)}
>
    {#each [1, 2, 3, 4, 5] as star}
        {#if readonly}
            <span
                class="star-glyph"
                class:filled={star <= displayRating}
                aria-hidden="true"
                style="width: {size}px; height: {size}px;"
            >
                <svg viewBox="0 0 24 24" width={size} height={size}>
                    <path
                        d="M12 2.4l2.92 5.92 6.53.95-4.72 4.6 1.11 6.51L12 17.3l-5.84 3.08 1.11-6.51-4.72-4.6 6.53-.95L12 2.4z"
                        fill={star <= displayRating ? "currentColor" : "none"}
                        stroke="currentColor"
                        stroke-width="1.8"
                        stroke-linejoin="round"
                    />
                </svg>
            </span>
        {:else}
            <button
                type="button"
                class="star-btn"
                class:filled={star <= displayRating}
                class:preview={hoverStar !== null && star <= hoverStar}
                {disabled}
                aria-label={rating === star
                    ? $_("metadata.clearRating", { default: "Clear rating" })
                    : $_("metadata.rateStars", {
                          values: { count: star },
                          default: `Rate ${star} out of 5`,
                      })}
                aria-pressed={rating === star}
                on:mouseenter={() => (hoverStar = star)}
                on:focus={() => (hoverStar = star)}
                on:blur={() => (hoverStar = null)}
                on:click={(e) => handleSelect(star, e)}
                on:keydown={(e) => handleKeydown(star, e)}
            >
                <svg viewBox="0 0 24 24" width={size} height={size} aria-hidden="true">
                    <path
                        d="M12 2.4l2.92 5.92 6.53.95-4.72 4.6 1.11 6.51L12 17.3l-5.84 3.08 1.11-6.51-4.72-4.6 6.53-.95L12 2.4z"
                        fill={star <= displayRating ? "currentColor" : "none"}
                        stroke="currentColor"
                        stroke-width="1.8"
                        stroke-linejoin="round"
                    />
                </svg>
            </button>
        {/if}
    {/each}
</div>

<style>
    .star-rating {
        display: inline-flex;
        align-items: center;
        gap: 2px;
        vertical-align: middle;
    }

    .star-rating.compact {
        gap: 1px;
    }

    .star-rating.disabled {
        opacity: 0.55;
        pointer-events: none;
    }

    .star-glyph {
        display: inline-flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
        opacity: 0.45;
    }

    .star-glyph.filled {
        color: var(--accent-primary);
        opacity: 1;
    }

    .star-btn {
        background: transparent;
        border: none;
        padding: 3px;
        margin: 0;
        cursor: pointer;
        display: inline-flex;
        align-items: center;
        justify-content: center;
        color: var(--text-subdued);
        border-radius: var(--radius-sm);
        transition:
            color 120ms ease,
            transform 120ms ease;
    }

    .star-rating.compact .star-btn {
        padding: 1px;
    }

    .star-btn.filled {
        color: var(--accent-primary);
    }

    .star-btn:hover,
    .star-btn:focus-visible {
        color: var(--accent-primary);
        transform: scale(1.12);
        outline: none;
    }

    .star-btn:focus-visible {
        box-shadow: 0 0 0 2px var(--accent-primary);
    }

    :global(html.layout-mobile) .star-rating:not(.compact):not(.readonly) .star-btn {
        min-width: 34px;
        min-height: 34px;
        padding: 6px;
    }

    @media (prefers-reduced-motion: reduce) {
        .star-btn {
            transition: none;
        }
        .star-btn:hover,
        .star-btn:focus-visible {
            transform: none;
        }
    }
</style>
