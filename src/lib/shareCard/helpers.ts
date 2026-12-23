import { proxyFetchBytes } from "$lib/api/tauri";

export type AspectRatio = "1:1" | "9:16";
export type CardTheme = "poster" | "vivid" | "vinyl" | "paper" | "polaroid" | "swiss";
export type CardFontId = "inter" | "serif" | "humanist" | "display" | "mono" | "script";

export interface CardFontMeta {
  id: CardFontId;
  label: string;
  family: string;
}

export const CARD_FONTS: CardFontMeta[] = [
  {
    id: "inter",
    label: "Inter",
    family: '"Inter Variable", "Inter", -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif',
  },
  {
    id: "serif",
    label: "Serif",
    family: 'Georgia, "Iowan Old Style", "Palatino Linotype", "Times New Roman", serif',
  },
  {
    id: "humanist",
    label: "Soft",
    family: '"Avenir Next", "Trebuchet MS", "Segoe UI", "Helvetica Neue", sans-serif',
  },
  {
    id: "display",
    label: "Bold",
    family: '"Arial Black", Impact, "Franklin Gothic Heavy", "Helvetica Neue", sans-serif',
  },
  {
    id: "mono",
    label: "Mono",
    family: '"Cascadia Mono", "SFMono-Regular", Menlo, Consolas, "Liberation Mono", monospace',
  },
  {
    id: "script",
    label: "Script",
    family: '"Segoe Print", "Bradley Hand", "Snell Roundhand", "Comic Sans MS", cursive',
  },
];

export interface CardTextColorSwatch {
  id: string;
  label: string;
  value: string;
}

export const CARD_TEXT_COLORS: CardTextColorSwatch[] = [
  { id: "auto", label: "Auto", value: "auto" },
  { id: "white", label: "White", value: "#ffffff" },
  { id: "ink", label: "Ink", value: "#18181b" },
  { id: "cream", label: "Cream", value: "#f4f1ea" },
  { id: "sun", label: "Gold", value: "#fde047" },
  { id: "sky", label: "Sky", value: "#93c5fd" },
  { id: "rose", label: "Rose", value: "#fda4af" },
  { id: "mint", label: "Mint", value: "#86efac" },
];

export function getCardFontFamily(fontId: CardFontId): string {
  return CARD_FONTS.find((f) => f.id === fontId)?.family ?? CARD_FONT;
}

export interface CardInk {
  primary: string;
  secondary: string;
  muted: string;
  rule: string;
}

export function resolveCardInk(
  override: string | null | undefined,
  defaults: CardInk
): CardInk {
  if (!override || override === "auto") return defaults;
  return {
    primary: override,
    secondary: hexToRgba(override, 0.82),
    muted: hexToRgba(override, 0.62),
    rule: hexToRgba(override, 0.24),
  };
}

/**
 * Adapts a text fill color to a user-chosen override while preserving hierarchy/alpha.
 * Returns the original color untouched when override is "auto" or empty.
 */
export function adaptInkColor(
  override: string | null | undefined,
  defaultColor: string
): string {
  if (!override || override === "auto") return defaultColor;
  const rgba = defaultColor.match(/rgba\(\s*\d+\s*,\s*\d+\s*,\s*\d+\s*,\s*([\d.]+)\s*\)/i);
  if (rgba) return hexToRgba(override, Number(rgba[1]));
  if (defaultColor === "#52525b" || defaultColor === "#71717a") {
    return hexToRgba(override, 0.72);
  }
  return override;
}

/**
 * Temporarily applies user-chosen font family and text color override to a
 * canvas 2D context for the duration of a synchronous draw callback.
 * Only affects `fillText` and `measureText`, leaving shapes, artwork, and
 * background fills untouched.
 */
export function withCardTypography(
  ctx: CanvasRenderingContext2D,
  fontId: CardFontId,
  textColor: string,
  draw: () => void
): void {
  const needsFont = fontId !== "inter";
  const needsColor = Boolean(textColor && textColor !== "auto");
  if (!needsFont && !needsColor) {
    draw();
    return;
  }

  const targetFamily = getCardFontFamily(fontId);
  const swapFont = (font: string): string => {
    if (!needsFont) return font;
    if (fontId !== "mono" && /ui-monospace|SFMono-Regular|Menlo|Consolas/i.test(font)) {
      return font;
    }
    return font.replace(
      /(?:"Inter(?:\s+Variable)?"|'Inter(?:\s+Variable)?'|Inter|ui-monospace).*$/i,
      targetFamily
    );
  };

  const origFillText = ctx.fillText;
  const origMeasureText = ctx.measureText;

  ctx.measureText = function (text: string): TextMetrics {
    if (!needsFont) return origMeasureText.call(ctx, text);
    const prev = ctx.font;
    ctx.font = swapFont(prev);
    const metrics = origMeasureText.call(ctx, text);
    ctx.font = prev;
    return metrics;
  };

  ctx.fillText = function (
    text: string,
    x: number,
    y: number,
    maxWidth?: number
  ): void {
    const prevFont = ctx.font;
    const prevFill = ctx.fillStyle;
    if (needsFont) ctx.font = swapFont(prevFont);
    if (needsColor && typeof prevFill === "string") {
      ctx.fillStyle = adaptInkColor(textColor, prevFill);
    }
    if (maxWidth !== undefined) origFillText.call(ctx, text, x, y, maxWidth);
    else origFillText.call(ctx, text, x, y);
    ctx.font = prevFont;
    ctx.fillStyle = prevFill;
  };

  try {
    draw();
  } finally {
    ctx.fillText = origFillText;
    ctx.measureText = origMeasureText;
  }
}

export interface CardThemeMeta {
  id: CardTheme;
  label: string;
  long: string;
  swatchBg: string;
  swatchAccent: string;
  swatchFg: string;
}

export const AUDION_ACCENT = "#6C5CE7";

export const CARD_THEMES: CardThemeMeta[] = [
  {
    id: "poster",
    label: "Poster",
    long: "Editorial Poster",
    swatchBg: "linear-gradient(155deg, #272936 0%, #0d0e14 100%)",
    swatchAccent: "#6C5CE7",
    swatchFg: "#ffffff",
  },
  {
    id: "vivid",
    label: "Vivid",
    long: "Vivid Gradient",
    swatchBg: "linear-gradient(135deg, #6C5CE7 0%, #c04d8a 100%)",
    swatchAccent: "#ffffff",
    swatchFg: "#ffffff",
  },
  {
    id: "vinyl",
    label: "Vinyl",
    long: "Vinyl Sleeve",
    swatchBg: "linear-gradient(135deg, #1b1c22 50%, #09090b 50%)",
    swatchAccent: "#a1a1aa",
    swatchFg: "#f4f4f5",
  },
  {
    id: "paper",
    label: "Paper",
    long: "Paper Editorial",
    swatchBg: "#f7f5f0",
    swatchAccent: "#6C5CE7",
    swatchFg: "#18181b",
  },
  {
    id: "polaroid",
    label: "Print",
    long: "Instant Print",
    swatchBg: "#18181d",
    swatchAccent: "#f4f1ea",
    swatchFg: "#f4f1ea",
  },
  {
    id: "swiss",
    label: "Swiss",
    long: "Swiss Grid",
    swatchBg: "#0b0c10",
    swatchAccent: "#6C5CE7",
    swatchFg: "rgba(255,255,255,0.65)",
  },
];

export const CARD_FONT =
  '"Inter", -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif';

const PREFS_KEY = "audion_share_card_prefs_v1";

export interface CardPreferences {
  aspectRatio: AspectRatio;
  theme: CardTheme;
  fontId: CardFontId;
  textColor: string;
}

const VALID_THEMES = new Set<string>(CARD_THEMES.map((t) => t.id));
const VALID_FONTS = new Set<string>(CARD_FONTS.map((f) => f.id));

export function loadCardPreferences(): CardPreferences {
  const defaults: CardPreferences = {
    aspectRatio: "1:1",
    theme: "poster",
    fontId: "inter",
    textColor: "auto",
  };
  try {
    if (typeof localStorage === "undefined") return defaults;
    const raw = localStorage.getItem(PREFS_KEY);
    if (!raw) return defaults;
    const parsed = JSON.parse(raw) as Partial<CardPreferences>;
    const aspectRatio: AspectRatio =
      parsed.aspectRatio === "9:16" ? "9:16" : "1:1";
    const theme: CardTheme =
      parsed.theme && VALID_THEMES.has(parsed.theme)
        ? (parsed.theme as CardTheme)
        : "poster";
    const fontId: CardFontId =
      parsed.fontId && VALID_FONTS.has(parsed.fontId)
        ? (parsed.fontId as CardFontId)
        : "inter";
    const textColor: string =
      typeof parsed.textColor === "string" &&
      (parsed.textColor === "auto" || /^#[0-9a-f]{6}$/i.test(parsed.textColor))
        ? parsed.textColor
        : "auto";
    return { aspectRatio, theme, fontId, textColor };
  } catch {
    return defaults;
  }
}

export function saveCardPreferences(prefs: CardPreferences): void {
  try {
    if (typeof localStorage === "undefined") return;
    localStorage.setItem(PREFS_KEY, JSON.stringify(prefs));
  } catch {
    // ignore storage errors
  }
}

function isTauriAssetUrl(src: string): boolean {
  return (
    src.startsWith("asset:") ||
    /\/\/(asset|tauri)\.localhost(?::\d+)?\//i.test(src)
  );
}

function blobToDataUrl(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(reader.result as string);
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });
}

export async function loadCardImage(
  src: string,
  logTag = "ShareCard"
): Promise<HTMLImageElement> {
  let finalSrc = src;
  if (src.startsWith("http") && !isTauriAssetUrl(src)) {
    try {
      const base64 = await proxyFetchBytes(src);
      const ext = src.split("?")[0].split(".").pop()?.toLowerCase();
      const mime =
        ext === "png"
          ? "image/png"
          : ext === "webp"
            ? "image/webp"
            : "image/jpeg";
      finalSrc = `data:${mime};base64,${base64}`;
    } catch (e) {
      console.warn(`[${logTag}] Failed to proxy fetch cover:`, e);
    }
  } else if (isTauriAssetUrl(src)) {
    try {
      const res = await fetch(src);
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      finalSrc = await blobToDataUrl(await res.blob());
    } catch (e) {
      console.warn(`[${logTag}] Failed to inline asset cover:`, e);
    }
  }
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = reject;
    img.src = finalSrc;
  });
}

export function roundRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number
) {
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.lineTo(x + w - r, y);
  ctx.quadraticCurveTo(x + w, y, x + w, y + r);
  ctx.lineTo(x + w, y + h - r);
  ctx.quadraticCurveTo(x + w, y + h, x + w - r, y + h);
  ctx.lineTo(x + r, y + h);
  ctx.quadraticCurveTo(x, y + h, x, y + h - r);
  ctx.lineTo(x, y + r);
  ctx.quadraticCurveTo(x, y, x + r, y);
  ctx.closePath();
}

export function getWrappedLines(
  ctx: CanvasRenderingContext2D,
  text: string,
  maxWidth: number
): string[] {
  const words = text.split(/\s+/).filter(Boolean);
  if (words.length === 0) return [""];
  const result: string[] = [];
  let current = "";
  for (let n = 0; n < words.length; n++) {
    const testLine = current ? `${current} ${words[n]}` : words[n];
    if (ctx.measureText(testLine).width > maxWidth && current) {
      result.push(current);
      current = words[n];
    } else {
      current = testLine;
    }
  }
  if (current) result.push(current);
  return result;
}

export function truncateText(
  ctx: CanvasRenderingContext2D,
  text: string,
  maxWidth: number
): string {
  if (!text) return "";
  if (ctx.measureText(text).width <= maxWidth) return text;
  const ellipsis = "…";
  let low = 0;
  let high = text.length;
  while (low < high) {
    const mid = Math.ceil((low + high) / 2);
    const candidate = text.slice(0, mid).trimEnd() + ellipsis;
    if (ctx.measureText(candidate).width <= maxWidth) {
      low = mid;
    } else {
      high = mid - 1;
    }
  }
  return low > 0 ? text.slice(0, low).trimEnd() + ellipsis : ellipsis;
}

export function fitTitleLines(
  ctx: CanvasRenderingContext2D,
  text: string,
  maxWidth: number,
  initialFontSize: number,
  minFontSize: number,
  fontWeight = 800,
  maxLines = 2,
  fontFamily = CARD_FONT
) {
  let fontSize = initialFontSize;
  while (fontSize >= minFontSize) {
    ctx.font = `${fontWeight} ${fontSize}px ${fontFamily}`;
    const lines = getWrappedLines(ctx, text, maxWidth);
    if (lines.length <= maxLines) {
      return { fontSize, lines };
    }
    fontSize -= 2;
  }
  ctx.font = `${fontWeight} ${minFontSize}px ${fontFamily}`;
  const wrapped = getWrappedLines(ctx, text, maxWidth);
  const clamped = wrapped.slice(0, maxLines);
  if (wrapped.length > maxLines) {
    clamped[maxLines - 1] = truncateText(
      ctx,
      clamped[maxLines - 1] + " " + wrapped.slice(maxLines).join(" "),
      maxWidth
    );
  }
  return { fontSize: minFontSize, lines: clamped };
}

export function fitLyricsLayout(
  ctx: CanvasRenderingContext2D,
  lyrics: string[],
  maxWidth: number,
  initialFontSize: number,
  maxHeight: number,
  minFontSize = 24,
  lineHeightRatio = 1.28,
  paragraphGapRatio = 0.28,
  fontWeight = 700,
  fontFamily = CARD_FONT
) {
  let fontSize = initialFontSize;
  while (fontSize >= minFontSize) {
    ctx.font = `${fontWeight} ${fontSize}px ${fontFamily}`;
    const lineHeight = fontSize * lineHeightRatio;
    const paragraphGap = fontSize * paragraphGapRatio;
    const blocks = lyrics.map((line) => getWrappedLines(ctx, line, maxWidth));
    const totalVisualLines = blocks.reduce((sum, b) => sum + b.length, 0);
    const totalHeight =
      totalVisualLines * lineHeight +
      Math.max(0, blocks.length - 1) * paragraphGap;
    if (totalHeight <= maxHeight || fontSize === minFontSize) {
      return { fontSize, lineHeight, paragraphGap, blocks, totalHeight };
    }
    fontSize -= 2;
  }
  return {
    fontSize: minFontSize,
    lineHeight: minFontSize * lineHeightRatio,
    paragraphGap: minFontSize * paragraphGapRatio,
    blocks: [lyrics],
    totalHeight: maxHeight,
  };
}

export function formatDurationTag(sec: number | null | undefined): string {
  if (!sec || !Number.isFinite(sec) || sec <= 0) return "";
  const mins = Math.floor(sec / 60);
  const secs = Math.floor(sec % 60);
  return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
}

export function formatTotalDuration(sec: number): string {
  if (!sec || !Number.isFinite(sec) || sec <= 0) return "";
  const totalMins = Math.round(sec / 60);
  if (totalMins < 60) return `${Math.max(1, totalMins)} min`;
  const hrs = Math.floor(totalMins / 60);
  const mins = totalMins % 60;
  return mins > 0 ? `${hrs} hr ${mins} min` : `${hrs} hr`;
}

export function formatTrackDuration(sec: number | null | undefined): string {
  if (!sec || !Number.isFinite(sec) || sec <= 0) return "";
  const mins = Math.floor(sec / 60);
  const secs = Math.floor(sec % 60);
  return `${mins}:${String(secs).padStart(2, "0")}`;
}

export function parseRgb(color: string): [number, number, number] {
  if (!color) return [108, 92, 231];
  const rgbMatch = color.match(/rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)/i);
  if (rgbMatch) {
    return [Number(rgbMatch[1]), Number(rgbMatch[2]), Number(rgbMatch[3])];
  }
  const clean = color.replace("#", "").trim();
  if (clean.length === 6) {
    return [
      parseInt(clean.substring(0, 2), 16) || 0,
      parseInt(clean.substring(2, 4), 16) || 0,
      parseInt(clean.substring(4, 6), 16) || 0,
    ];
  }
  if (clean.length === 3) {
    return [
      parseInt(clean[0] + clean[0], 16) || 0,
      parseInt(clean[1] + clean[1], 16) || 0,
      parseInt(clean[2] + clean[2], 16) || 0,
    ];
  }
  return [108, 92, 231];
}

export function hexToRgba(hex: string, alpha: number): string {
  if (!hex) return `rgba(63, 63, 70, ${alpha})`;
  const [r, g, b] = parseRgb(hex);
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}

export function rgbToHex(r: number, g: number, b: number): string {
  const clamp = (n: number) => Math.max(0, Math.min(255, Math.round(n)));
  return `#${((1 << 24) + (clamp(r) << 16) + (clamp(g) << 8) + clamp(b))
    .toString(16)
    .slice(1)}`;
}

export function shiftColor(color: string, factor: number): string {
  const [r, g, b] = parseRgb(color);
  return rgbToHex(r * factor, g * factor, b * factor);
}

export function getRelativeLuminance(color: string): number {
  const [r, g, b] = parseRgb(color).map((v) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

export function extractColorsFromCover(img: HTMLImageElement): string[] {
  try {
    const off = document.createElement("canvas");
    off.width = 4;
    off.height = 4;
    const octx = off.getContext("2d");
    if (!octx) return [];
    octx.drawImage(img, 0, 0, 4, 4);
    const data = octx.getImageData(0, 0, 4, 4).data;
    const hexes: string[] = [];
    for (let i = 0; i < data.length; i += 16) {
      hexes.push(rgbToHex(data[i], data[i + 1], data[i + 2]));
    }
    return hexes;
  } catch {
    return [];
  }
}

/**
 * WebView-safe cover blur using progressive offscreen downscale + upscale.
 * Avoids `ctx.filter = "blur(...)"` which is slow or unsupported on some mobile WebViews.
 */
export function drawBlurredCover(
  ctx: CanvasRenderingContext2D,
  img: HTMLImageElement,
  width: number,
  height: number,
  options: { dimAlpha?: number; scale?: number; blurSteps?: number } = {}
): void {
  const dimAlpha = options.dimAlpha ?? 0.45;
  const coverScale = options.scale ?? 1.15;
  const steps = options.blurSteps ?? 2;

  try {
    // Progressive downscale to a tiny aspect-matched buffer creates a smooth Gaussian-like blur
    const ratio = width / Math.max(1, height);
    let tw = Math.max(16, Math.round(ratio >= 1 ? 64 : 64 * ratio));
    let th = Math.max(16, Math.round(ratio >= 1 ? 64 / ratio : 64));

    const off = document.createElement("canvas");
    off.width = tw;
    off.height = th;
    const octx = off.getContext("2d");
    if (!octx) throw new Error("No 2d context");

    octx.imageSmoothingEnabled = true;
    octx.imageSmoothingQuality = "high";

    // Draw cover-fitted image into first pass
    const s = Math.max(tw / img.width, th / img.height) * coverScale;
    const dw = img.width * s;
    const dh = img.height * s;
    octx.drawImage(img, (tw - dw) / 2, (th - dh) / 2, dw, dh);

    // Second soft pass through an even smaller canvas for creamy blur without banding
    let source: HTMLCanvasElement = off;
    for (let i = 0; i < steps; i++) {
      const next = document.createElement("canvas");
      next.width = Math.max(10, Math.round(source.width * 0.45));
      next.height = Math.max(10, Math.round(source.height * 0.45));
      const nctx = next.getContext("2d");
      if (!nctx) break;
      nctx.imageSmoothingEnabled = true;
      nctx.imageSmoothingQuality = "high";
      nctx.drawImage(source, 0, 0, next.width, next.height);
      source = next;
    }

    ctx.save();
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "high";
    // Draw slightly oversized to hide edge clamping
    const bleed = 24;
    ctx.drawImage(source, -bleed, -bleed, width + bleed * 2, height + bleed * 2);
    ctx.fillStyle = `rgba(8, 9, 13, ${dimAlpha})`;
    ctx.fillRect(0, 0, width, height);
    ctx.restore();
  } catch {
    ctx.save();
    ctx.fillStyle = "#090a0e";
    ctx.fillRect(0, 0, width, height);
    ctx.restore();
  }
}

/**
 * Draws the shared Vivid Gradient background driven by the cover palette.
 * Returns whether light text should be used (always true here because we darken overly bright stops).
 */
export function drawVividBackground(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  palette: string[],
  coverImg: HTMLImageElement | null
): { primary: string; secondary: string } {
  const c0 = palette[0] || AUDION_ACCENT;
  const c1 = palette[1] || shiftColor(c0, 0.7);
  const c2 = palette[2] || "#1c1738";

  // Keep vivid colors energetic while capping extreme luminance for crisp white text contrast
  const primary = getRelativeLuminance(c0) > 0.42 ? shiftColor(c0, 0.62) : c0;
  const secondary = getRelativeLuminance(c1) > 0.36 ? shiftColor(c1, 0.55) : c1;
  const deep = getRelativeLuminance(c2) > 0.24 ? shiftColor(c2, 0.4) : c2;

  const base = ctx.createLinearGradient(0, 0, width, height);
  base.addColorStop(0, primary);
  base.addColorStop(0.55, secondary);
  base.addColorStop(1, deep);
  ctx.fillStyle = base;
  ctx.fillRect(0, 0, width, height);

  if (coverImg) {
    ctx.save();
    ctx.globalAlpha = 0.24;
    drawBlurredCover(ctx, coverImg, width, height, { dimAlpha: 0.1, scale: 1.2 });
    ctx.restore();
  }

  // Soft radial highlight + vignette for depth
  const glow = ctx.createRadialGradient(
    width * 0.2,
    height * 0.18,
    20,
    width * 0.2,
    height * 0.18,
    width * 0.85
  );
  glow.addColorStop(0, "rgba(255, 255, 255, 0.16)");
  glow.addColorStop(1, "rgba(255, 255, 255, 0)");
  ctx.fillStyle = glow;
  ctx.fillRect(0, 0, width, height);

  const scrim = ctx.createLinearGradient(0, 0, 0, height);
  scrim.addColorStop(0, "rgba(0, 0, 0, 0.08)");
  scrim.addColorStop(1, "rgba(0, 0, 0, 0.36)");
  ctx.fillStyle = scrim;
  ctx.fillRect(0, 0, width, height);

  return { primary, secondary };
}

/**
 * Draws the compact Audion mark (3-bar mini waveform) + "AUDION" wordmark.
 */
export function drawAudionWatermark(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  options: {
    color?: string;
    accent?: string;
    fontSize?: number;
    align?: "left" | "right" | "center";
  } = {}
): void {
  const color = options.color ?? "rgba(255, 255, 255, 0.62)";
  const accent = options.accent ?? AUDION_ACCENT;
  const fontSize = options.fontSize ?? 22;
  const align = options.align ?? "left";
  const label = "AUDION";

  ctx.save();
  ctx.font = `700 ${fontSize}px ${CARD_FONT}`;
  const textW = ctx.measureText(label).width;
  const barW = Math.max(3, Math.round(fontSize * 0.14));
  const barGap = Math.max(3, Math.round(fontSize * 0.13));
  const markW = barW * 3 + barGap * 2;
  const markGap = Math.round(fontSize * 0.42);
  const totalW = markW + markGap + textW;

  let startX = x;
  if (align === "right") startX = x - totalW;
  else if (align === "center") startX = x - totalW / 2;

  const midY = y - fontSize * 0.34;
  const heights = [fontSize * 0.42, fontSize * 0.84, fontSize * 0.56];
  ctx.fillStyle = accent;
  heights.forEach((h, i) => {
    const bx = startX + i * (barW + barGap);
    const by = midY - h / 2;
    roundRect(ctx, bx, by, barW, h, barW / 2);
    ctx.fill();
  });

  ctx.textAlign = "left";
  ctx.fillStyle = color;
  ctx.fillText(label, startX + markW + markGap, y);
  ctx.restore();
}
