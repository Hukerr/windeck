import { boundedDelta, screenPoint, supports, usage, type PointerMode, type Report } from './mirror';

// One controller per armed session. Its event listeners live only as long as
// that session. Discard pending events on blur, screen rotation or disconnect.
export function controlSurface(
  canvas: HTMLCanvasElement, mode: PointerMode, mask: number,
  send: (report: Report) => Promise<void>, release: () => void,
) {
  const abort = new AbortController();
  const { signal } = abort;
  const keys = new Set<number>();
  const queue: { input: Report; moving: boolean; time: number }[] = [];
  let pointer: number | null = null;
  let sending = false;
  let lastMove = 0;

  async function drain() {
    if (sending) return;
    sending = true;
    try {
      while (!signal.aborted && queue.length) {
        const next = queue.shift()!;
        if (performance.now() - next.time > 300) { release(); return; }
        await send(next.input);
      }
    } catch { if (!signal.aborted) release(); }
    finally { sending = false; }
  }
  function forward(input: Report, moving = false) {
    if (signal.aborted) return;
    const tail = queue.at(-1);
    // Coalesce moves, never a press/release. Preserve relative distances.
    if (moving && tail?.moving && input.type === tail.input.type) {
      if (input.type === 'mouse' && tail.input.type === 'mouse') {
        input.dx = boundedDelta(input.dx + tail.input.dx);
        input.dy = boundedDelta(input.dy + tail.input.dy);
      }
      tail.input = input;
      return;
    }
    if (queue.length >= 12) { release(); return; }
    queue.push({ input, moving, time: performance.now() });
    void drain();
  }
  const point = (event: PointerEvent, drag: boolean) => screenPoint(
    canvas.getBoundingClientRect(), canvas.width / canvas.height, event.clientX, event.clientY, drag,
  );
  const contact = (event: PointerEvent, down: boolean, move = false) => {
    const pos = point(event, pointer !== null);
    if (!pos) return;
    if (mode === 'touch') forward({ type: 'touch', ...pos, down }, move);
    else forward({ type: 'mouse', buttons: down ? 1 : 0, wheel: 0,
      dx: move ? boundedDelta(event.movementX) : 0, dy: move ? boundedDelta(event.movementY) : 0 }, move);
  };
  if (supports(mask, mode)) {
    canvas.addEventListener('pointerdown', (e) => {
      if (!e.isPrimary || e.button !== 0 || pointer !== null || !point(e, false)) return;
      e.preventDefault();
      canvas.setPointerCapture(e.pointerId);
      pointer = e.pointerId;
      contact(e, true);
    }, { signal });
    canvas.addEventListener('pointermove', (e) => {
      if (!e.isPrimary || (e.pointerId !== pointer && (pointer !== null || mode !== 'mouse' || e.buttons))) return;
      if (mode === 'touch' && performance.now() - lastMove < 12) return;
      lastMove = performance.now();
      contact(e, pointer !== null, true);
    }, { signal });
    canvas.addEventListener('pointerup', (e) => {
      if (e.pointerId !== pointer) return;
      contact(e, false);
      pointer = null;
    }, { signal });
    canvas.addEventListener('lostpointercapture', (e) => { if (pointer === e.pointerId) release(); }, { signal });
    canvas.addEventListener('pointercancel', release, { signal });
    if (mode === 'mouse') canvas.addEventListener('wheel', (e) => {
      if (e.ctrlKey || !e.deltaY || !screenPoint(canvas.getBoundingClientRect(), canvas.width / canvas.height, e.clientX, e.clientY)) return;
      e.preventDefault();
      forward({ type: 'mouse', buttons: pointer === null ? 0 : 1, dx: 0, dy: 0, wheel: -Math.sign(e.deltaY) });
    }, { signal, passive: false });
  }
  function key(e: KeyboardEvent) {
    if (e.code === 'Escape') { e.preventDefault(); release(); return; }
    if (!(mask & 8) || e.isComposing || e.metaKey || e.code.startsWith('Meta')) return;
    const id = usage(e.code);
    if (!id && !/^(Shift|Control|Alt)(Left|Right)$/.test(e.code)) return;
    e.preventDefault();
    if (e.repeat) return;
    if (id) {
      if (e.type === 'keyup') keys.delete(id);
      else if (keys.size < 6) keys.add(id);
    }
    forward({ type: 'keys', control: e.ctrlKey, alt: e.altKey, shift: e.shiftKey, keys: [...keys] });
  }
  window.addEventListener('keydown', key, { signal });
  window.addEventListener('keyup', key, { signal });
  window.addEventListener('blur', release, { signal });
  document.addEventListener('visibilitychange', () => { if (document.hidden) release(); }, { signal });
  return {
    home() {
      if (!(mask & 4)) return;
      forward({ type: 'home', down: true });
      forward({ type: 'home', down: false });
    },
    destroy() {
      abort.abort();
      if (pointer !== null && canvas.hasPointerCapture(pointer)) canvas.releasePointerCapture(pointer);
      queue.length = 0;
      keys.clear();
    },
  };
}
