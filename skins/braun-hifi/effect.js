// Braun Hi-Fi Acoustic Matrix & Tape Reel Telemetry Overlay
// Adapts to active scheme accent color and light/dark data-theme attribute.
let rafId = null;
let angle = 0;

function parseHexRgb(hex) {
  if (typeof hex !== 'string') return { r: 255, g: 79, b: 0 };
  const clean = hex.trim().replace(/^#/, '');
  const full = clean.length === 3
    ? clean[0] + clean[0] + clean[1] + clean[1] + clean[2] + clean[2]
    : clean.slice(0, 6);
  const num = parseInt(full, 16);
  if (Number.isNaN(num)) return { r: 255, g: 79, b: 0 };
  return {
    r: (num >> 16) & 255,
    g: (num >> 8) & 255,
    b: num & 255,
  };
}

function drawSpeakerMatrix(w, h, isLight) {
  const dotInk = isLight ? '22, 22, 20' : '243, 242, 238';
  const spacing = 14;
  const cols = 10;
  const rows = 8;

  // Top-right corner acoustic grille
  for (let gx = 0; gx < cols; gx++) {
    for (let gy = 0; gy < rows; gy++) {
      const fade = Math.max(0, 1 - (gx + gy) / (cols + rows - 2));
      if (fade <= 0.05) continue;
      const x = w - 26 - gx * spacing;
      const y = 76 + gy * spacing;
      ctx.fillStyle = `rgba(${dotInk}, ${(fade * (isLight ? 0.075 : 0.06)).toFixed(3)})`;
      ctx.beginPath();
      ctx.arc(x, y, 1.35, 0, Math.PI * 2);
      ctx.fill();
    }
  }
}

function drawCalibrationReel(cx, cy, radius, rotation, rgb, isLight) {
  const neutralInk = isLight ? '22, 22, 20' : '243, 242, 238';

  ctx.save();
  ctx.translate(cx, cy);
  ctx.rotate(rotation);

  // Outer dashed precision calibration ring
  ctx.strokeStyle = `rgba(${neutralInk}, ${isLight ? 0.07 : 0.055})`;
  ctx.lineWidth = 1;
  ctx.setLineDash([4, 8]);
  ctx.beginPath();
  ctx.arc(0, 0, radius, 0, Math.PI * 2);
  ctx.stroke();

  // Accent-tinted rotating tape-reel arc segments
  ctx.setLineDash([]);
  ctx.strokeStyle = `rgba(${rgb.r}, ${rgb.g}, ${rgb.b}, ${isLight ? 0.14 : 0.12})`;
  ctx.lineWidth = 1.75;
  for (let s = 0; s < 3; s++) {
    const start = (s * Math.PI * 2) / 3;
    ctx.beginPath();
    ctx.arc(0, 0, radius * 0.72, start, start + 0.75);
    ctx.stroke();
  }

  ctx.restore();
}

function render() {
  const w = canvas.clientWidth || window.innerWidth;
  const h = canvas.clientHeight || window.innerHeight;
  ctx.clearRect(0, 0, w, h);

  const isLight = document.documentElement.getAttribute('data-theme') === 'light';
  const rgb = parseHexRgb(accent);

  drawSpeakerMatrix(w, h, isLight);
  drawCalibrationReel(w - 92, 128, 62, angle, rgb, isLight);
  drawCalibrationReel(84, h - 134, 48, -angle * 0.7, rgb, isLight);

  angle += 0.0022;
  rafId = requestAnimationFrame(render);
}

render();
return () => {
  if (rafId) cancelAnimationFrame(rafId);
};
