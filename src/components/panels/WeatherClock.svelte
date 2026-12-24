<script lang="ts">
  import { onMount } from 'svelte';
  import { getClockCalendar } from '../../lib/calendar';
  import PixelDigits from './PixelDigits.svelte';
  import WeatherCalendar from './WeatherCalendar.svelte';

  let { en, lake, editing }: { en: boolean; lake: HTMLCanvasElement | undefined; editing: boolean } = $props();
  let open = $state(false);
  const hint = $derived(en ? 'Open calendar' : '打开日历');
  // Windows local time stays independent of both the forecast city and the selected hour.
  let now = $state.raw(new Date());
  const calendar = $derived(getClockCalendar(now, en));
  const local = $derived(en ? 'Windows local time' : '电脑本地时间');

  onMount(() => {
    let timer: number;
    const update = () => {
      clearTimeout(timer);
      if (document.hidden) return;
      now = new Date();
      timer = window.setTimeout(update, 60_000 - now.getTime() % 60_000);
    };
    update();
    document.addEventListener('visibilitychange', update);
    window.addEventListener('focus', update);
    return () => {
      clearTimeout(timer);
      document.removeEventListener('visibilitychange', update);
      window.removeEventListener('focus', update);
    };
  });
</script>

<div class="almanac">
  <time datetime={calendar.iso} title={local} aria-label="{local} {calendar.time}">
    <PixelDigits value={calendar.time} />
  </time>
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
  .divider {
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
    .almanac { left: 4%; right: 4%; }
    .divider { display: none; }
    .lunar svg { display: none; }
  }
  @container (max-width: 214px) {
    .almanac { flex-direction: column; justify-content: center; gap: 6px; text-align: center; }
    .lunar { justify-content: center; }
  }
</style>
