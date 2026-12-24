import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { longpress } from './longpress';

function createFakeElement() {
  const target = new EventTarget();
  const captureListeners = new Map<string, Set<EventListener>>();

  return {
    addEventListener(type: string, listener: EventListener, options?: boolean | AddEventListenerOptions) {
      const capture = typeof options === 'boolean' ? options : !!options?.capture;
      if (capture) {
        if (!captureListeners.has(type)) captureListeners.set(type, new Set());
        captureListeners.get(type)!.add(listener);
      } else {
        target.addEventListener(type, listener, options);
      }
    },
    removeEventListener(type: string, listener: EventListener, options?: boolean | EventListenerOptions) {
      const capture = typeof options === 'boolean' ? options : !!options?.capture;
      if (capture) {
        captureListeners.get(type)?.delete(listener);
      } else {
        target.removeEventListener(type, listener, options);
      }
    },
    dispatchEvent(event: Event) {
      let stopped = false;
      const origStop = event.stopPropagation.bind(event);
      event.stopPropagation = () => {
        stopped = true;
        origStop();
      };
      for (const listener of captureListeners.get(event.type) ?? []) {
        listener.call(this, event);
      }
      if (stopped) return !event.defaultPrevented;
      return target.dispatchEvent(event);
    },
  } as unknown as HTMLElement;
}

function makeTouchEvent(type: string, clientX: number, clientY: number, touchesCount = 1) {
  const touch = { clientX, clientY } as Touch;
  const touches = Array.from({ length: touchesCount }, () => touch);
  const ev = new Event(type, { bubbles: true, cancelable: true }) as TouchEvent;
  Object.defineProperty(ev, 'touches', { value: touches });
  return ev;
}

describe('longpress Svelte action', () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date'] });
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('triggers onLongPress after holding past duration and suppresses trailing click', () => {
    const el = createFakeElement();
    const onLongPress = vi.fn();
    const childClick = vi.fn();
    el.addEventListener('click', childClick);

    const action = longpress(el, { onLongPress, duration: 480 });
    el.dispatchEvent(makeTouchEvent('touchstart', 120, 240));

    vi.advanceTimersByTime(479);
    expect(onLongPress).not.toHaveBeenCalled();

    vi.advanceTimersByTime(1);
    expect(onLongPress).toHaveBeenCalledTimes(1);
    expect(onLongPress).toHaveBeenCalledWith(
      expect.objectContaining({
        clientX: 120,
        clientY: 240,
      })
    );

    // Trailing synthetic click should be swallowed
    el.dispatchEvent(new Event('click', { bubbles: true, cancelable: true }));
    expect(childClick).not.toHaveBeenCalled();

    action.destroy();
  });

  it('cancels longpress when finger moves beyond threshold', () => {
    const el = createFakeElement();
    const onLongPress = vi.fn();

    const action = longpress(el, { onLongPress, duration: 480, moveThreshold: 10 });
    el.dispatchEvent(makeTouchEvent('touchstart', 100, 100));
    el.dispatchEvent(makeTouchEvent('touchmove', 115, 100));

    vi.advanceTimersByTime(600);
    expect(onLongPress).not.toHaveBeenCalled();

    action.destroy();
  });

  it('cancels longpress when touchend occurs before duration', () => {
    const el = createFakeElement();
    const onLongPress = vi.fn();

    const action = longpress(el, { onLongPress, duration: 480 });
    el.dispatchEvent(makeTouchEvent('touchstart', 50, 50));
    vi.advanceTimersByTime(200);
    el.dispatchEvent(makeTouchEvent('touchend', 50, 50, 0));

    vi.advanceTimersByTime(400);
    expect(onLongPress).not.toHaveBeenCalled();

    action.destroy();
  });
});
