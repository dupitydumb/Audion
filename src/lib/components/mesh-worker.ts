let canvas: OffscreenCanvas;
let ctx: OffscreenCanvasRenderingContext2D;
let SIZE = 48;

let currentColors: number[][] = [
  [10, 10, 10], [10, 10, 10], [10, 10, 10], [10, 10, 10],
];
let targetColors = currentColors.map((c) => [...c]);
let transitionStart = 0;
const TRANSITION_MS = 600;

let speed = 1;
let baseSpeed = 1;
let elapsed = 0; // accumulated virtual time, decoupled from speed changes
let lastRaf = 0;
let lastDrawTime = 0;
let maxFps = 0;
let cachedImageData: ImageData | null = null;
let paused = false;
let isVisible = true;
let isPlaying = false;
let rafHandle = 0;
let spread = 0.22; // orbit radius: how far each blob wanders from its anchor corner
let sharpness = 3.5; // blob edge falloff exponent (lower => softer/blurrier blend, higher => crisper blobs)
let blurPx = 50; // target CSS blur equivalent (0..100), baked into the low-res buffer
let saturation = 1.4; // target saturation multiplier (0.5..4), baked into the low-res buffer
let blurBufA: Float32Array | null = null;
let blurBufB: Float32Array | null = null;

function applyFloatGaussianApproxBlur(data: Uint8ClampedArray, size: number, radius: number) {
  if (radius <= 0 || size < 4) return;
  const needed = size * size * 3;
  if (!blurBufA || blurBufA.length !== needed) {
    blurBufA = new Float32Array(needed);
    blurBufB = new Float32Array(needed);
  }
  const src = blurBufA;
  const tmp = blurBufB!;
  const invWindow = 1 / (radius * 2 + 1);

  for (let i = 0, j = 0; i < data.length; i += 4, j += 3) {
    src[j] = data[i];
    src[j + 1] = data[i + 1];
    src[j + 2] = data[i + 2];
  }

  // Three separable float box-blur passes closely match a smooth Gaussian without 8-bit contour rings
  for (let pass = 0; pass < 3; pass++) {
    // Horizontal pass: src -> tmp
    for (let y = 0; y < size; y++) {
      const rowOff = y * size;
      let sr = 0, sg = 0, sb = 0;
      for (let dx = -radius; dx <= radius; dx++) {
        const cx = dx < 0 ? 0 : dx >= size ? size - 1 : dx;
        const idx = (rowOff + cx) * 3;
        sr += src[idx];
        sg += src[idx + 1];
        sb += src[idx + 2];
      }
      for (let x = 0; x < size; x++) {
        const tIdx = (rowOff + x) * 3;
        tmp[tIdx] = sr * invWindow;
        tmp[tIdx + 1] = sg * invWindow;
        tmp[tIdx + 2] = sb * invWindow;

        const outX = x - radius < 0 ? 0 : x - radius;
        const inX = x + radius + 1 >= size ? size - 1 : x + radius + 1;
        const outIdx = (rowOff + outX) * 3;
        const inIdx = (rowOff + inX) * 3;
        sr += src[inIdx] - src[outIdx];
        sg += src[inIdx + 1] - src[outIdx + 1];
        sb += src[inIdx + 2] - src[outIdx + 2];
      }
    }

    // Vertical pass: tmp -> src
    for (let x = 0; x < size; x++) {
      let sr = 0, sg = 0, sb = 0;
      for (let dy = -radius; dy <= radius; dy++) {
        const cy = dy < 0 ? 0 : dy >= size ? size - 1 : dy;
        const tIdx = (cy * size + x) * 3;
        sr += tmp[tIdx];
        sg += tmp[tIdx + 1];
        sb += tmp[tIdx + 2];
      }
      for (let y = 0; y < size; y++) {
        const sIdx = (y * size + x) * 3;
        src[sIdx] = sr * invWindow;
        src[sIdx + 1] = sg * invWindow;
        src[sIdx + 2] = sb * invWindow;

        const outY = y - radius < 0 ? 0 : y - radius;
        const inY = y + radius + 1 >= size ? size - 1 : y + radius + 1;
        const outIdx = (outY * size + x) * 3;
        const inIdx = (inY * size + x) * 3;
        sr += tmp[inIdx] - tmp[outIdx];
        sg += tmp[inIdx + 1] - tmp[outIdx + 1];
        sb += tmp[inIdx + 2] - tmp[outIdx + 2];
      }
    }
  }

  // Write back with tiny ordered dither to prevent visible 8-bit banding on dark gradients
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const p = y * size + x;
      const dither = (((x & 1) ^ (y & 1)) - 0.5) * 0.5;
      const sIdx = p * 3;
      const dIdx = p * 4;
      data[dIdx] = src[sIdx] + dither;
      data[dIdx + 1] = src[sIdx + 1] + dither;
      data[dIdx + 2] = src[sIdx + 2] + dither;
    }
  }
}

function hexToRgb(hex: string): number[] {
  const n = parseInt(hex.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

function lerp(a: number, b: number, t: number) {
  return a + (b - a) * t;
}

function scheduleNextFrame() {
  if (!paused && isVisible) {
    rafHandle = requestAnimationFrame(draw);
  } else {
    rafHandle = 0;
  }
}

function draw(time: number) {
  const targetFps = isPlaying ? maxFps : (maxFps > 0 ? Math.min(maxFps, 10) : 10);
  if (targetFps > 0 && lastDrawTime > 0 && time - lastDrawTime < 1000 / targetFps) {
    scheduleNextFrame();
    return;
  }
  lastDrawTime = time;
  const dt = lastRaf ? Math.min(time - lastRaf, 100) : 0;
  lastRaf = time;
  elapsed += dt * speed;
  const t = elapsed * 0.00052;

  const fadeT = Math.min(1, (time - transitionStart) / TRANSITION_MS);
  const easeT = fadeT < 1 ? 1 - Math.pow(1 - fadeT, 3) : 1;
  const colors = currentColors.map((c, i) => [
    lerp(c[0], targetColors[i][0], easeT),
    lerp(c[1], targetColors[i][1], easeT),
    lerp(c[2], targetColors[i][2], easeT),
  ]);
  if (fadeT >= 1) currentColors = colors.map((c) => [...c]);

  const orbit = spread * 1.15;
  const points = [
    { x: 0.30 + orbit * Math.sin(t * 1.0), y: 0.30 + orbit * Math.cos(t * 1.3) },
    { x: 0.70 + orbit * Math.cos(t * 0.85), y: 0.30 + orbit * Math.sin(t * 1.15) },
    { x: 0.30 + orbit * Math.sin(t * 1.25), y: 0.70 + orbit * Math.cos(t * 0.9) },
    { x: 0.70 + orbit * Math.cos(t * 1.4), y: 0.70 + orbit * Math.sin(t * 0.75) },
  ];

  if (!cachedImageData || cachedImageData.width !== SIZE || cachedImageData.height !== SIZE) {
    cachedImageData = ctx.createImageData(SIZE, SIZE);
  }
  const imageData = cachedImageData;
  for (let py = 0; py < SIZE; py++) {
    for (let px = 0; px < SIZE; px++) {
      const x = px / SIZE;
      const y = py / SIZE;

      let totalWeight = 0, r = 0, g = 0, b = 0;
      for (let i = 0; i < 4; i++) {
        const dx = x - points[i].x;
        const dy = y - points[i].y;
        const dist = Math.sqrt(dx * dx + dy * dy) + 0.001;
        const weight = 1 / Math.pow(dist, sharpness);
        totalWeight += weight;
        r += colors[i][0] * weight;
        g += colors[i][1] * weight;
        b += colors[i][2] * weight;
      }

      let nr = r / totalWeight;
      let ng = g / totalWeight;
      let nb = b / totalWeight;
      if (saturation !== 1) {
        const luma = 0.2126 * nr + 0.7152 * ng + 0.0722 * nb;
        nr = luma + (nr - luma) * saturation;
        ng = luma + (ng - luma) * saturation;
        nb = luma + (nb - luma) * saturation;
      }

      const idx = (py * SIZE + px) * 4;
      imageData.data[idx] = nr;
      imageData.data[idx + 1] = ng;
      imageData.data[idx + 2] = nb;
      imageData.data[idx + 3] = 255;
    }
  }

  if (blurPx > 0) {
    const effectiveBlur = Math.min(blurPx, 60);
    const radius = Math.min(
      Math.floor(SIZE / 3),
      Math.max(1, Math.round((effectiveBlur / 50) * Math.max(3, SIZE / 7))),
    );
    applyFloatGaussianApproxBlur(imageData.data, SIZE, radius);
  }

  ctx.putImageData(imageData, 0, 0);
  scheduleNextFrame();
}

self.onmessage = (e: MessageEvent) => {
  if (e.data.type === "init") {
    canvas = e.data.canvas;
    if (typeof e.data.maxFps === "number") maxFps = e.data.maxFps;
    if (typeof e.data.quality === "number") SIZE = maxFps > 0 && maxFps <= 15 ? Math.min(e.data.quality, 32) : Math.min(e.data.quality, 64);
    if (typeof e.data.playing === "boolean") isPlaying = e.data.playing;
    if (typeof e.data.visible === "boolean") isVisible = e.data.visible;
    if (typeof e.data.speed === "number") {
      baseSpeed = e.data.speed;
      speed = isPlaying ? baseSpeed : baseSpeed * 0.25;
    }
    if (typeof e.data.spread === "number") spread = e.data.spread;
    if (typeof e.data.sharpness === "number") sharpness = e.data.sharpness;
    if (typeof e.data.blur === "number") blurPx = e.data.blur;
    if (typeof e.data.saturation === "number") saturation = e.data.saturation;
    canvas.width = SIZE;
    canvas.height = SIZE;
    ctx = canvas.getContext("2d")!;
    if (e.data.colors) {
      currentColors = e.data.colors.map(hexToRgb);
      targetColors = currentColors.map((c) => [...c]);
    }
    paused = e.data.enabled === false;
    lastRaf = 0;
    if (!paused && isVisible) {
      rafHandle = requestAnimationFrame(draw);
    }
  } else if (e.data.type === "visibility") {
    isVisible = e.data.visible !== false;
    if (isVisible && !paused && !rafHandle) {
      lastRaf = 0;
      rafHandle = requestAnimationFrame(draw);
    } else if (!isVisible && rafHandle) {
      cancelAnimationFrame(rafHandle);
      rafHandle = 0;
    }
  } else if (e.data.type === "colors") {
    targetColors = (e.data.colors as string[]).map(hexToRgb);
    transitionStart = performance.now();
    if (!paused && isVisible && !rafHandle) {
      lastRaf = 0;
      rafHandle = requestAnimationFrame(draw);
    }
  } else if (e.data.type === "settings") {
    if (typeof e.data.speed === "number") {
      baseSpeed = e.data.speed;
      speed = isPlaying ? baseSpeed : baseSpeed * 0.25;
    }
    if (typeof e.data.spread === "number") spread = e.data.spread;
    if (typeof e.data.sharpness === "number") sharpness = e.data.sharpness;
    if (typeof e.data.blur === "number") blurPx = e.data.blur;
    if (typeof e.data.saturation === "number") saturation = e.data.saturation;
    const cappedQuality = typeof e.data.quality === "number" ? (maxFps > 0 && maxFps <= 15 ? Math.min(e.data.quality, 32) : Math.min(e.data.quality, 64)) : SIZE;
    if (cappedQuality !== SIZE) {
      SIZE = cappedQuality;
      canvas.width = SIZE;
      canvas.height = SIZE;
    }
    if (typeof e.data.enabled === "boolean" && e.data.enabled !== !paused) {
      paused = !e.data.enabled;
      if (!paused && isVisible) {
        lastRaf = 0;
        cancelAnimationFrame(rafHandle);
        rafHandle = requestAnimationFrame(draw);
      } else {
        cancelAnimationFrame(rafHandle);
        rafHandle = 0;
      }
    }
  } else if (e.data.type === "playback") {
    if (typeof e.data.playing === "boolean") {
      isPlaying = e.data.playing;
      speed = isPlaying ? baseSpeed : baseSpeed * 0.25;
      if (!paused && isVisible && !rafHandle) {
        lastRaf = 0;
        rafHandle = requestAnimationFrame(draw);
      }
    }
  }
};

export {};