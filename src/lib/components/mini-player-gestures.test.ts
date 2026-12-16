import { describe, it, expect } from "vitest";
import {
  computeTouchVelocity,
  evaluateHorizontalSwipe,
  evaluateVerticalGesture,
  applyRubberBandDrag,
} from "./mini-player-gestures";

describe("mini-player gesture helpers", () => {
  it("computes recent touch velocity inside the sampling window", () => {
    const samples = [
      { pos: 100, time: 0 },
      { pos: 110, time: 200 },
      { pos: 170, time: 260 },
    ];
    expect(computeTouchVelocity(samples, 270, 120)).toBeCloseTo(1.0, 2);
    expect(computeTouchVelocity([{ pos: 10, time: 100 }], 110)).toBe(0);
  });

  it("maps swipe left to next and swipe right to prev via distance or flick velocity", () => {
    // Below both thresholds -> no skip
    expect(evaluateHorizontalSwipe(-28, -0.2, 320)).toBeNull();
    // Distance threshold met
    expect(evaluateHorizontalSwipe(-60, -0.1, 320)).toBe("next");
    expect(evaluateHorizontalSwipe(62, 0.1, 320)).toBe("prev");
    // Flick velocity met with modest distance
    expect(evaluateHorizontalSwipe(-24, -0.55, 320)).toBe("next");
    expect(evaluateHorizontalSwipe(24, 0.55, 320)).toBe("prev");
    // Opposing flick velocity must not commit
    expect(evaluateHorizontalSwipe(-24, 0.55, 320)).toBeNull();
  });

  it("allows expand upward always and dismiss downward only when paused/stopped", () => {
    expect(evaluateVerticalGesture(-40, -0.1, false)).toBe("expand");
    expect(evaluateVerticalGesture(-22, -0.45, false)).toBe("expand");

    // Downward swipe blocked while playing
    expect(evaluateVerticalGesture(65, 0.6, false)).toBeNull();

    // Downward swipe commits when paused/stopped on phone
    expect(evaluateVerticalGesture(46, 0.1, true)).toBe("dismiss");
    expect(evaluateVerticalGesture(20, 0.52, true)).toBe("dismiss");
    expect(evaluateVerticalGesture(20, 0.1, true)).toBeNull();
  });

  it("clamps downward rubber-band resistance cleanly", () => {
    expect(applyRubberBandDrag(-10)).toBe(0);
    expect(applyRubberBandDrag(50)).toBeCloseTo(8);
    expect(applyRubberBandDrag(300)).toBe(18);
  });
});
