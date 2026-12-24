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

function hexToRgb(hex: string): number[] {
  const n = parseInt(hex.slice(1), 16);
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

function lerp(a: number, b: number, t: number) {
  return a + (b - a) * t;
}

function draw(time: number) {
  if (maxFps > 0 && lastDrawTime > 0 && time - lastDrawTime < 1000 / maxFps) {
    if (!paused && isVisible && isPlaying) {
      rafHandle = requestAnimationFrame(draw);
    } else {
      rafHandle = 0;
    }
    return;
  }
  lastDrawTime = time;
  const dt = lastRaf ? time - lastRaf : 0;
  lastRaf = time;
  elapsed += dt * speed;
  const t = elapsed * 0.00028;

  const fadeT = Math.min(1, (time - transitionStart) / TRANSITION_MS);
  const easeT = fadeT < 1 ? 1 - Math.pow(1 - fadeT, 3) : 1;
  const colors = currentColors.map((c, i) => [
    lerp(c[0], targetColors[i][0], easeT),
    lerp(c[1], targetColors[i][1], easeT),
    lerp(c[2], targetColors[i][2], easeT),
  ]);
  if (fadeT >= 1) currentColors = colors.map((c) => [...c]);

  const points = [
    { x: 0.25 + spread * Math.sin(t * 1.0), y: 0.25 + spread * Math.cos(t * 1.3) },
    { x: 0.75 + spread * Math.cos(t * 0.8), y: 0.25 + spread * Math.sin(t * 1.1) },
    { x: 0.25 + spread * Math.sin(t * 1.2), y: 0.75 + spread * Math.cos(t * 0.9) },
    { x: 0.75 + spread * Math.cos(t * 1.4), y: 0.75 + spread * Math.sin(t * 0.7) },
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

      const idx = (py * SIZE + px) * 4;
      imageData.data[idx] = r / totalWeight;
      imageData.data[idx + 1] = g / totalWeight;
      imageData.data[idx + 2] = b / totalWeight;
      imageData.data[idx + 3] = 255;
    }
  }

  ctx.putImageData(imageData, 0, 0);
  if (!paused && isVisible && isPlaying) {
    rafHandle = requestAnimationFrame(draw);
  } else {
    rafHandle = 0;
  }
}

self.onmessage = (e: MessageEvent) => {
  if (e.data.type === "init") {
    canvas = e.data.canvas;
    if (typeof e.data.maxFps === "number") maxFps = e.data.maxFps;
    if (typeof e.data.quality === "number") SIZE = maxFps > 0 && maxFps <= 15 ? Math.min(e.data.quality, 32) : Math.min(e.data.quality, 64);
    if (typeof e.data.speed === "number") {
      baseSpeed = e.data.speed;
      speed = baseSpeed;
    }
    if (typeof e.data.spread === "number") spread = e.data.spread;
    if (typeof e.data.sharpness === "number") sharpness = e.data.sharpness;
    canvas.width = SIZE;
    canvas.height = SIZE;
    ctx = canvas.getContext("2d")!;
    if (e.data.colors) {
      currentColors = e.data.colors.map(hexToRgb);
      targetColors = currentColors.map((c) => [...c]);
    }
    paused = e.data.enabled === false;
    lastRaf = 0;
    if (!paused && isVisible && isPlaying) {
      rafHandle = requestAnimationFrame(draw);
    } else if (!paused && isVisible) {
      draw(performance.now());
    }
  } else if (e.data.type === "visibility") {
    isVisible = e.data.visible !== false;
    if (isVisible && !paused && isPlaying && !rafHandle) {
      lastRaf = 0;
      rafHandle = requestAnimationFrame(draw);
    } else if (!isVisible && rafHandle) {
      cancelAnimationFrame(rafHandle);
      rafHandle = 0;
    }
  } else if (e.data.type === "colors") {
    targetColors = (e.data.colors as string[]).map(hexToRgb);
    transitionStart = performance.now();
    if (!paused && isVisible && !isPlaying && !rafHandle) {
      draw(performance.now());
    }
  } else if (e.data.type === "settings") {
    if (typeof e.data.speed === "number") {
      baseSpeed = e.data.speed;
      speed = baseSpeed;
    }
    if (typeof e.data.spread === "number") spread = e.data.spread;
    if (typeof e.data.sharpness === "number") sharpness = e.data.sharpness;
    const cappedQuality = typeof e.data.quality === "number" ? (maxFps > 0 && maxFps <= 15 ? Math.min(e.data.quality, 32) : Math.min(e.data.quality, 64)) : SIZE;
    if (cappedQuality !== SIZE) {
      SIZE = cappedQuality;
      canvas.width = SIZE;
      canvas.height = SIZE;
    }
    if (typeof e.data.enabled === "boolean" && e.data.enabled !== !paused) {
      paused = !e.data.enabled;
      if (!paused && isVisible && isPlaying) {
        lastRaf = 0;
        cancelAnimationFrame(rafHandle);
        rafHandle = requestAnimationFrame(draw);
      } else {
        cancelAnimationFrame(rafHandle);
        rafHandle = 0;
        if (!paused && isVisible) {
          draw(performance.now());
        }
      }
    }
  } else if (e.data.type === "playback") {
    if (typeof e.data.playing === "boolean") {
      isPlaying = e.data.playing;
      speed = isPlaying ? baseSpeed : baseSpeed * 0.15;
      if (isPlaying && !paused && isVisible && !rafHandle) {
        lastRaf = 0;
        rafHandle = requestAnimationFrame(draw);
      } else if (!isPlaying && rafHandle) {
        cancelAnimationFrame(rafHandle);
        rafHandle = 0;
      }
    }
  }
};

export {};