<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { api, isTauriRuntime } from '../../lib/api';
  import { getClockCalendar } from '../../lib/calendar';
  import { clockFace, clockFormats, parseClockFormat, type ClockFormat } from '../../lib/weather-clock';
  import FlipDigits from './FlipDigits.svelte';
  import WeatherCalendar from './WeatherCalendar.svelte';

  let { en, lake, editing }: { en: boolean; lake: HTMLCanvasElement | undefined; editing: boolean } = $props();
  let open = $state(false);
  const hint = $derived(en ? 'Open calendar' : '打开日历');
  // Windows local time stays independent of both the forecast city and the selected hour.
  let now = $state.raw(new Date());
  const calendar = $derived(getClockCalendar(now, en));
  const local = $derived(en ? 'Windows local time' : '电脑本地时间');

  const storageKey = 'windeck_weather_clock_format';
  function loadFormat() {
    try { return parseClockFormat(localStorage.getItem(storageKey)); }
    catch { return 'auto' as const; }
  }

  let format = $state<ClockFormat>(loadFormat());
  let systemHour12 = $state(new Intl.DateTimeFormat(undefined, { hour: 'numeric' }).resolvedOptions().hour12 ?? false);
  let choosing = $state(false);
  let trigger: HTMLButtonElement;
  let options = $state<HTMLDivElement>();
  let display: FlipDigits;
  const face = $derived(clockFace(now, format, systemHour12, en));
  const labels = $derived(en
    ? { auto: 'Auto', '24': '24-hour', '12': '12-hour' }
    : { auto: '自动', '24': '24 小时', '12': '12 小时' });
  const formatHint = $derived(en ? 'Choose time format' : '选择时间制式');

  async function toggleFormats() {
    choosing = !choosing;
    if (!choosing) return;
    await tick();
    options?.querySelector<HTMLButtonElement>('[aria-pressed="true"]')?.focus({ preventScroll: true });
  }

  function dismiss() {
    choosing = false;
    trigger.focus({ preventScroll: true });
  }

  function choose(value: ClockFormat) {
    format = value;
    try {
      if (value === 'auto') localStorage.removeItem(storageKey);
      else localStorage.setItem(storageKey, value);
    } catch { /* A blocked storage area only limits persistence. */ }
    dismiss();
  }

  function leave(event: Event) {
    if (choosing && event.target instanceof Node && !trigger.contains(event.target) && !options?.contains(event.target)) {
      choosing = false;
    }
  }

  function navigate(event: KeyboardEvent, index: number) {
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      dismiss();
      return;
    }
    const step = ['ArrowRight', 'ArrowDown'].includes(event.key) ? 1 : ['ArrowLeft', 'ArrowUp'].includes(event.key) ? -1 : 0;
    if (step && options) {
      event.preventDefault();
      const buttons = options.querySelectorAll('button');
      buttons[(index + step + buttons.length) % buttons.length].focus({ preventScroll: true });
    }
  }

  onMount(() => {
    let timer: number;
    let request = 0;
    const update = () => {
      clearTimeout(timer);
      if (document.hidden) return;
      now = new Date();
      display.syncBeat();
      timer = window.setTimeout(update, 60_000 - now.getTime() % 60_000);
      // WebView2's locale may not reflect the user's customized Windows clock.
      if (isTauriRuntime()) {
        const id = ++request;
        void api.weatherClockHour12().then(result => {
          if (request === id && result !== null) systemHour12 = result;
        }).catch(() => { /* Keep the locale default when Windows is unavailable. */ });
      }
    };
    const sync = (event: StorageEvent) => {
      if (event.key === storageKey || event.key === null) format = loadFormat();
    };
    const blur = () => { choosing = false; };
    update();
    document.addEventListener('visibilitychange', update);
    window.addEventListener('focus', update);
    window.addEventListener('blur', blur);
    window.addEventListener('storage', sync);
    return () => {
      ++request;
      clearTimeout(timer);
      document.removeEventListener('visibilitychange', update);
      window.removeEventListener('focus', update);
      window.removeEventListener('blur', blur);
      window.removeEventListener('storage', sync);
    };
  });
</script>

<svelte:window onpointerdown={leave} onfocusin={leave} />

<div class="almanac">
  <button bind:this={trigger} class="clock" type="button" disabled={editing} aria-expanded={choosing && !editing}
    title="{local} · {labels[format]} · {formatHint}" aria-label="{local} {face.label} · {labels[format]} · {formatHint}"
    onclick={toggleFormats}>
    <time datetime={calendar.iso} aria-label={face.label}>
      <FlipDigits bind:this={display} digits={face.digits} period={face.period} />
    </time>
  </button>
  {#if choosing && !editing}
    <div class="formats" bind:this={options} role="group" aria-label={formatHint}>
      {#each clockFormats as option, index}
        <button type="button" aria-pressed={format === option} onclick={() => choose(option)} onkeydown={e => navigate(e, index)}>
          <span>{labels[option]}</span>
          <small>{option === 'auto' ? (en ? 'System' : '跟随系统') : clockFace(now, option, systemHour12, en).label}</small>
        </button>
      {/each}
    </div>
  {/if}
  <div class="divider" aria-hidden="true"></div>
  <button type="button" class="dates" title={hint} aria-haspopup="dialog" disabled={editing}
    aria-label="{hint} · {calendar.solar} {calendar.weekday} · {calendar.moon}" onclick={() => open = true}>
    <span class="solar">{calendar.solar} <span>{calendar.weekday}</span></span>
    <span class="lunar">
      <svg width="12" height="12" viewBox="0 0 12 12" fill="currentColor" shape-rendering="crispEdges" aria-hidden="true">
        <path d="M4 0h2v1H5v2H4v3h1v2h2v1h3V8h2v1h-1v1h-1v1H8v1H4v-1H2v-1H1V8H0V4h1V2h1V1h2z M9 1h1v1h1v1h-1v1H9V3H8V2h1z" />
      </svg>
      {calendar.moon}
    </span>
  </button>
</div>

{#if open && !editing && lake}
  <WeatherCalendar {en} {now} {lake} onClose={() => open = false} />
{/if}

<style>
  .almanac {
    position: absolute;
    inset: auto var(--gutter) var(--graph);
    height: var(--clock);
    display: flex;
    align-items: center;
    justify-content: space-between;
    max-width: 430px;
    margin: auto;
    padding-bottom: 1%;
    border-bottom: 1px dashed color-mix(in srgb, var(--past) 42%, transparent);
    white-space: nowrap;
    line-height: 1.25;
    font-weight: 600;
  }
  .clock {
    flex: 1;
    min-width: 0;
    max-width: 46%;
    padding: 4px 0 6px;
    color: inherit;
    border-radius: 4px;
  }
  time { display: block; container-type: inline-size; }
  .clock:enabled { cursor: pointer; }
  .clock:enabled:is(:hover, :focus-visible, [aria-expanded="true"]) {
    filter: brightness(1.15);
    outline: 1px dashed var(--past);
    outline-offset: 2px;
  }
  .formats {
    position: absolute;
    bottom: 100%;
    left: 0;
    max-width: 100%;
    width: 268px;
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 2px;
    padding: 4px;
    border: 1px solid color-mix(in srgb, var(--past) 65%, var(--bank));
    border-radius: 8px;
    background: var(--bank);
    box-shadow: 0 4px 0 #0004, 0 6px 24px #0004;
    z-index: 3;
    font-size: clamp(11px, 3.5cqw, 13px);
  }
  .formats button {
    display: grid;
    justify-items: center;
    gap: 3px;
    padding: 7px 0;
    border-radius: 4px;
    cursor: pointer;
    color: var(--paper);
  }
  .formats button:hover { background: #ffffff1f; }
  .formats button[aria-pressed="true"] { background: var(--paper); color: var(--bank); }
  .formats button:focus-visible { outline: 1px dashed currentColor; outline-offset: -3px; }
  .formats small { font-size: .84em; opacity: .85; }
  .divider {
    margin: 0 2%;
    width: 2px;
    height: 56%;
    background: repeating-linear-gradient(var(--past) 0 2px, transparent 2px 5px);
    opacity: .58;
  }
  .dates { display: grid; gap: clamp(2px, 1cqw, 5px); text-align: inherit; color: inherit; }
  .dates:enabled { cursor: pointer; }
  .dates:enabled:is(:hover, :focus-visible) {
    background: #ffffff13;
    box-shadow: 0 0 0 4px #ffffff13;
    outline: 1px dashed var(--past);
    outline-offset: 3px;
  }
  .solar { font-size: clamp(11px, 4cqw, 18px); }
  .solar span { margin-left: .25em; }
  .lunar {
    display: flex;
    align-items: center;
    gap: .48em;
    font-size: clamp(10px, 3.52cqw, 16px);
    font-weight: 500;
    color: color-mix(in srgb, var(--paper) 74%, var(--past));
  }
  .lunar svg { width: .92em; height: .92em; }
  @container (max-width: 249px) {
    .almanac { left: 4%; right: 4%; gap: 3%; }
    .divider { display: none; }
    .lunar svg { display: none; }
  }
  @container (max-width: 214px) {
    .almanac { flex-direction: column; justify-content: center; gap: 4px; text-align: center; }
    .clock { flex: none; width: 100px; max-width: 100%; padding: 2px 0; }
    .formats { font-size: 10px; }
    .lunar { justify-content: center; }
  }
</style>
