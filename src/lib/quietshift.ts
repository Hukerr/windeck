import { mount, tick } from 'svelte';
import { Channel, invoke } from '@tauri-apps/api/core';
import App from '../App.svelte';
import { appStore as app } from './stores/app.svelte';
import { taskStore as tasks } from './stores/tasks.svelte';
import { loadView } from './routes';
import { MODULES } from './catalog';
import { PRIMARY_HUBS } from './navigation';
import { validSession, type Session } from './quietshift-state';

const routes = MODULES.map(m => m.id);
const hubs = PRIMARY_HUBS.map(h => h.id);
const main = () => document.querySelector<HTMLElement>('main.app-canvas');
const search = () => document.querySelector<HTMLInputElement>('[data-qs-search]');
const delay = (ms: number) => new Promise(resolve => setTimeout(resolve, ms));
type Message = { id: number; method: string; params: Session | null };
const reply = (id: number, value: unknown) => invoke('quietshift_reply', { id, value });

function snapshot(): Session | null {
  const el = main();
  const field = search();
  if (!el || app.paletteOpen !== !!field) return null;
  const s: Session = {
    schema: 1, route: app.activeRoute, hub: app.activeHub, previous: app.lastHubId,
    tab: app.visibleTab, detail: app.resolvedTab, expanded: app.advancedExpanded,
    scroll: Math.round(el.scrollTop), drive: tasks.storageDrive,
    palette: field ? {
      query: field.value, start: field.selectionStart ?? 0, end: field.selectionEnd ?? 0,
      index: Number(field.closest<HTMLElement>('[data-qs-palette]')?.dataset.index ?? 0),
      direction: field.selectionDirection ?? 'none', focused: document.activeElement === field,
      scroll: Math.round(document.querySelector('[data-qs-results]')?.scrollTop ?? 0),
    } : null,
  };
  return validSession(s, routes, hubs) ? s : null;
}

function watchChanges() {
  let last = performance.now();
  let composing = false;
  let pointer = false;
  const dirty = new WeakSet<HTMLElement>();
  let latest = '';
  let timer: ReturnType<typeof setTimeout> | undefined;
  const changed = () => {
    last = performance.now();
    if (timer) return;
    timer = setTimeout(() => {
      timer = undefined;
      if (!app.quiet?.authorized || composing || !main()) return;
      const s = snapshot();
      const key = JSON.stringify(s);
      if (s && key !== latest) {
        latest = key;
        void reply(0, s).catch(() => {});
      }
    }, 75);
  };
  for (const event of ['input', 'click', 'scroll', 'keydown', 'selectionchange', 'focusin', 'resize']) {
    window.addEventListener(event, changed, { capture: true, passive: true });
  }
  window.addEventListener('input', e => {
    if (e.target instanceof HTMLElement && e.target !== search() &&
        e.target.matches('textarea, input, select, [contenteditable]')) {
      if (!e.target.hasAttribute('data-qs-persisted')) dirty.add(e.target);
    }
  }, true);
  window.addEventListener('compositionstart', () => { composing = true; });
  window.addEventListener('compositionend', () => { composing = false; changed(); });
  for (const name of ['pointerdown', 'dragstart']) {
    window.addEventListener(name, () => { pointer = true; }, true);
  }
  for (const name of ['pointerup', 'pointercancel', 'dragend', 'drop', 'blur']) {
    window.addEventListener(name, () => { pointer = false; changed(); }, true);
  }
  const editing = () => {
    // Do not keep a reference to a detached editor or copy sensitive values.
    for (const field of document.querySelectorAll<HTMLElement>('textarea, input, select, [contenteditable]')) {
      if (!dirty.has(field)) continue;
      // Clearing a value may itself be an unsaved edit.
      return true;
    }
    return false;
  };
  return () => !composing && !pointer && !editing() && performance.now() - last > 2000 &&
    !app.loading && !app.busyLabel && !app.updateApplyBusy && !app.elevation.active &&
    !tasks.activeBadges.length && !tasks.healthOpen && !tasks.viewingResult && main()?.dataset.ready === 'true' &&
    !document.querySelector('dialog[open], [role="dialog"]:not([data-qs-palette]), [role="alertdialog"], [aria-modal=true]:not([data-qs-palette]), [data-qs-busy]') &&
    (!document.activeElement?.matches('input,textarea,select,[contenteditable]') || document.activeElement === search());
}

async function restore(target: HTMLElement, saved: Session | null) {
  if (saved) {
    // Set display state directly. navigate() would write history or run a deep link.
    app.activeRoute = saved.route;
    app.activeHub = saved.hub;
    app.lastHubId = saved.previous;
    app.activeTab = saved.tab;
    app.resolvedTab = saved.detail;
    if (saved.drive) tasks.selectStorageDrive(saved.drive);
  }
  await Promise.all([app.init(), tasks.init()]);
  if (saved) {
    app.advancedExpanded = saved.expanded;
    app.paletteRestore = saved.palette;
    app.paletteOpen = !!saved.palette;
  }
  // A cold --open may resolve a different route during init.
  if (app.inTauri) await loadView(app.activeRoute);
  mount(App, { target });
  await tick();
  if (!saved) return;
  // A background WebView can suspend animation frames. Use layout reads after
  // Svelte ticks and bounded retries for asynchronously populated panels.
  for (let i = 0; i < 40; i++) {
    await tick();
    const el = main();
    if (el && el.dataset.ready === 'true') {
      el.scrollTop = saved.scroll;
      if (Math.abs(el.scrollTop - saved.scroll) <= 1) break;
    }
    await delay(40);
  }
  if (saved.palette && search()?.value !== saved.palette.query) throw Error('Search restoration failed');
  if (main()?.dataset.ready !== 'true') throw Error('View did not finish loading');
  if (!main() || app.activeRoute !== saved.route || app.activeHub !== saved.hub ||
      (saved.tab && app.visibleTab !== saved.tab)) throw Error('View restoration failed');
}

export async function startMain(target: HTMLElement) {
  if (!app.inTauri) return restore(target, null);
  let live = false;
  let ready = () => false;
  let expected: Session | null = null;
  let lastSession = '';
  // A user navigating during probation may be loading a lazy route.
  const healthy = () => live && !!app.overview && !!main() && !main()?.querySelector('[data-qs-view-error]');
  const start = async (saved: Session | null) => {
    await restore(target, saved);
    ready = watchChanges();
    live = true;
  };

  const channel = new Channel<Message>();
  async function handle({ method, params }: Message) {
    switch (method) {
      case 'restore':
        if (live || (params !== null && !validSession(params, routes, hubs))) return false;
        await loadView(params?.route ?? 'overview');
        expected = params;
        return true;
      case 'engage':
        if (live || JSON.stringify(params) !== JSON.stringify(expected)) return false;
        await start(expected);
        return healthy();
      case 'snapshot': {
        const s = ready() && snapshot();
        if (!s) return { busy: true };
        const digest = JSON.stringify(s);
        if ((params as { seal?: boolean } | null)?.seal) {
          if (lastSession !== digest) return { busy: true };
          target.inert = true;
        }
        lastSession = digest;
        return s;
      }
      case 'resume':
        target.inert = false;
        if (app.paletteOpen) search()?.focus({ preventScroll: true });
        return true;
      case 'health': return healthy();
      case 'focus': {
        if (!expected?.palette?.focused) return true;
        const field = search();
        if (!field) return false;
        const { start, end, direction } = expected.palette;
        field.focus({ preventScroll: true });
        field.setSelectionRange(start, end, direction);
        return document.activeElement === field && field.selectionStart === start && field.selectionEnd === end;
      }
      default: return false;
    }
  }
  channel.onmessage = req => {
    void handle(req).catch(() => false).then(result => reply(req.id, result));
  };
  const role = await invoke<string>('quietshift_attach', { pipe: channel });
  if (role === 'standalone') await restore(target, null);
  else if (role === 'live') await start(null);
}
