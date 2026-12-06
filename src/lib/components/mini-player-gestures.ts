export interface TouchVelocitySample {
  pos: number;
  time: number;
}

export function computeTouchVelocity(
  samples: TouchVelocitySample[],
  now: number,
  windowMs = 120,
): number {
  const recent = samples.filter((s) => now - s.time <= windowMs);
  if (recent.length < 2) return 0;
  const first = recent[0];
  const last = recent[recent.length - 1];
  const dt = last.time - first.time;
  if (dt <= 8) return 0;
  return (last.pos - first.pos) / dt; // px per ms
}

export function evaluateHorizontalSwipe(
  dx: number,
  vx: number,
  containerWidth = 320,
): "next" | "prev" | null {
  const distThreshold = Math.max(48, containerWidth * 0.18);
  const velThreshold = 0.42; // px/ms

  const committed =
    Math.abs(dx) >= distThreshold ||
    (Math.abs(vx) >= velThreshold && Math.abs(dx) >= 20 && Math.sign(vx) === Math.sign(dx));

  if (!committed) return null;
  // Carousel convention: swipe left (dx < 0) advances to next, swipe right (dx > 0) goes previous
  return dx < 0 ? "next" : "prev";
}

export function evaluateVerticalGesture(
  dy: number,
  vy: number,
  canDismiss: boolean,
): "expand" | "dismiss" | null {
  if (dy <= -36 || (vy <= -0.4 && dy <= -20)) {
    return "expand";
  }
  if (canDismiss && (dy >= 42 || (vy >= 0.45 && dy >= 16))) {
    return "dismiss";
  }
  return null;
}

export function applyRubberBandDrag(delta: number, limit = 18, factor = 0.16): number {
  if (delta <= 0) return 0;
  return Math.min(limit, delta * factor);
}
