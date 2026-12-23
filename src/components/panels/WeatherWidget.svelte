<script lang="ts">
  import { onDestroy } from 'svelte';
  import { ChevronDown, LoaderCircle, LocateFixed, RefreshCw, Search, X } from 'lucide-svelte';
  import { appStore } from '../../lib/stores/app.svelte';
  import type { DashboardWidgetItem } from '../../lib/types';
  import {
    conditionAt, decodeCity, encodeCity, exampleDay, hourScene, searchCities, watchForecast,
    type LiveWeather, type WeatherCity,
  } from '../../lib/weather';
  import { sceneColors, weatherArt } from '../../lib/weather-art';
  import PixelDigits from './PixelDigits.svelte';
  import WeatherClock from './WeatherClock.svelte';
  import WeatherGrip from './WeatherGrip.svelte';

  let { widget, editing, accent, floating = false, onCityChange }: {
    widget: DashboardWidgetItem;
    editing: boolean;
    accent: string;
    floating?: boolean;
    onCityChange?: (target: string) => void;
  } = $props();
  const en = $derived(appStore.settings.language === 'en-US');
  const t = (zh: string, english: string) => en ? english : zh;
  const target = $derived(widget.target);
  const city = $derived(decodeCity(target));
  let live = $state.raw<LiveWeather | null>(null);
  let pinned = $state<number | null>(null);
  let hover = $state<number | null>(null);
  let retry = $state<() => void>(() => {});

  $effect(() => {
    pinned = null;
    hover = null;
    live = null;
    if (!city) return;
    const controller = watchForecast(city, result => { live = result; });
    retry = controller.retry;
    return controller.stop;
  });

  const day = $derived(city ? live?.forecast : exampleDay);
  const date = $derived(day?.date);
  $effect(() => {
    if (date) pinned = null;
  });
  const current = $derived(city ? live?.hour ?? 0 : 7);
  const hour = $derived(hover ?? pinned ?? current);
  const scene = $derived(hourScene(day ?? exampleDay, day ? hour : 22));
  const colors = $derived(sceneColors(scene));
  const temperature = $derived(day ? Math.round(day.hours[hour].temperature) : null);
  const condition = $derived(day ? conditionAt(day, hour, en) : '');
  const name = $derived(widget.customTitle || city?.name || t('选择城市', 'Choose city'));
  const clock = $derived(`${String(hour).padStart(2, '0')}:00`);
  const bars = $derived.by(() => {
    if (!day) return [];
    const values = day.hours.map(h => h.temperature);
    const lo = Math.min(...values), delta = Math.max(...values) - lo;
    return values.map(v => delta ? 16 + 78 * (v - lo) / delta : 52);
  });

  function inspect(event: PointerEvent & { currentTarget: HTMLInputElement }) {
    const bounds = event.currentTarget.getBoundingClientRect();
    const index = Math.max(0, Math.min(23, Math.floor((event.clientX - bounds.left) * 24 / bounds.width)));
    if (event.buttons || event.pointerType === 'touch') pinned = index;
    hover = index;
  }

  let dialog: HTMLDialogElement;
  let input: HTMLInputElement;
  let query = $state('');
  let results = $state<WeatherCity[]>([]);
  let status = $state<'idle' | 'pending' | 'none' | 'error'>('idle');
  let search: AbortController | undefined;

  function resetSearch() {
    search?.abort();
    results = [];
    status = 'idle';
  }
  function openCity() {
    query = '';
    resetSearch();
    dialog.showModal();
    input.focus();
  }
  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (query.trim().length < 2) return;
    resetSearch();
    const controller = new AbortController();
    search = controller;
    status = 'pending';
    try {
      const choices = await searchCities(query, en, controller.signal);
      if (controller.signal.aborted) return;
      results = choices;
      status = choices.length ? 'idle' : 'none';
    } catch {
      if (!controller.signal.aborted) status = 'error';
    }
  }
  function choose(place: WeatherCity | null) {
    dialog.close();
    const location = place ? encodeCity(place) : '';
    if (onCityChange) onCityChange(location);
    else void appStore.updateDashboardWidget(widget.id, { target: location });
  }
  onDestroy(() => search?.abort());
</script>

<div class="weather" data-no-i18n style:--bank={colors[0]} style:--paper={colors[6]} style:--past={colors[4]} style:--future={colors[2]}
  style:--tint={widget.accent === 'auto' ? colors[6] : accent}>
  <div class="postcard" class:floating>
    <canvas use:weatherArt={scene} aria-hidden="true"></canvas>
    {#if !editing && (appStore.inTauri || floating)}
      <WeatherGrip {floating} {en} />
    {/if}
    <div class="caption">
      <button type="button" disabled={editing} onclick={openCity}
        title={city ? `${city.name} · ${city.region}` : t('选择城市', 'Choose city')}
        aria-label={city || widget.customTitle ? `${name} · ${t('选择城市', 'Choose city')}` : name}>
        <span class="truncate">{name}</span><ChevronDown size="0.8em" class="shrink-0" />
      </button>
      {#if day}
        <div class="condition">
          {#if !city}{t('示例', 'Demo')}{' · '}{:else if widget.customTitle}<span class="block truncate">{city.name}</span>{/if}{condition}
        </div>
        {#if city}
          <a href="https://open-meteo.com/" target="_blank" rel="noreferrer noopener" class="credit">Open-Meteo</a>
        {/if}
      {/if}
    </div>
    <WeatherClock {en} />
    {#if day && temperature !== null}
      <div class="temperature" title="{temperature} °C" role="img" aria-label="{temperature} °C">
        <PixelDigits value={temperature} />
      </div>
      <div class="timeline">
        {#if live?.failed}
          <button class="restore" type="button" onclick={retry} disabled={editing}>
            <RefreshCw size={12} />{t('缓存 · 重试', 'Cached · Retry')}
          </button>
        {:else if pinned !== null}
          <button class="restore" type="button" disabled={editing} onclick={() => { pinned = hover = null; }}>
            <LocateFixed size={12} />{city ? t('现在', 'Now') : t('重置', 'Reset')}
          </button>
        {/if}
        <div class="chart" style:--position={`${(hour + 0.5) * 100 / 24}%`}>
          <div class="time" class:english={en}>{t('预报', 'Forecast')} {clock}</div>
          <div class="bars" aria-hidden="true">
            {#each bars as v, i}
              <div class="column" class:past={i < hour} class:chosen={i === hour} class:adjacent={Math.abs(i - hour) === 1}>
                <div class="bar" style:height="{v}%"></div>
              </div>
            {/each}
            <svg class="marker" viewBox="0 0 24 24" fill="currentColor" shape-rendering="crispEdges">
              {#if scene.sky === 'rain' || scene.sky === 'storm'}
                <path d="M11 0h2v2h2v3h2v3h2v3h2v4h1v3h-2v3h-3v2H7v-2H4v-3H2v-5h1v-3h2V7h2V4h2V2h2z" />
              {:else if scene.sky === 'snow'}
                <path d="M11 0h2v5l3-3 1 2-4 4v2l6-3 1-5h2l-1 5h3v2l-5 1-4 2 4 2 5 1v2h-3l1 5h-2l-1-5-6-3v2l4 4-1 2-3-3v5h-2v-5l-3 3-1-2 4-4v-2l-6 3-1 5H2l1-5H0v-2l5-1 4-2-4-2-5-1V7h3L2 2h2l1 5 6 3V8L7 4l1-2 3 3z" />
              {:else if scene.phase === 'night'}
                <path d="M11 0h2v2h-2v3h-1v6h1v3h2v2h3v1h5v-1h3v2h-2v2h-2v2h-3v1H8v-1H5v-2H3v-2H1v-3H0V9h1V6h2V4h2V2h3V1h3z" />
              {:else}
                <path d="M8 0h8v1h3v2h2v2h2v3h1v8h-1v3h-2v2h-2v2h-3v1H8v-1H5v-2H3v-2H1v-3H0V8h1V5h2V3h2V1h3z" />
              {/if}
            </svg>
          </div>
          <div class="axis" aria-hidden="true">
            {#each ['00', '06', '12', '18'] as label}<span>{label}</span>{/each}
          </div>
          <input type="range" min="0" max="23" step="1" disabled={editing} value={hour}
            aria-label={t('逐小时气温，使用方向键选择时间', 'Hourly weather, use arrow keys to select a time')}
            aria-valuetext="{clock} · {temperature} °C · {condition}"
            onpointermove={inspect} onpointerdown={inspect}
            onpointerleave={() => hover = null} onpointercancel={() => hover = null}
            oninput={(event) => { pinned = event.currentTarget.valueAsNumber; hover = null; }}
            onkeydown={(event) => { if (event.key === 'Escape') pinned = hover = null; }} />
        </div>
      </div>
    {:else}
      <div class="waiting" role="status">
        {#if live?.failed}
          {t('暂时无法获取天气', 'Weather unavailable')}
          <button type="button" onclick={retry} disabled={editing}><RefreshCw size={14} />{t('重试', 'Retry')}</button>
        {:else}
          <LoaderCircle class="motion-safe:animate-spin" size={15} /> {t('正在获取预报…', 'Loading forecast…')}
        {/if}
      </div>
    {/if}
  </div>

  <dialog bind:this={dialog} onclose={resetSearch} aria-label={t('选择城市', 'Choose city')}
    class="m-auto w-[min(392px,92vw)] max-h-[86vh] overflow-auto rounded-2xl border border-border-strong bg-panel p-5 text-ink shadow-2xl backdrop:bg-black/45 backdrop:backdrop-blur-sm">
    <div class="flex items-center justify-between gap-2">
      <h3 class="text-[16px] font-semibold">{t('选择城市', 'Choose city')}</h3>
      <button type="button" class="rounded-lg p-1 text-ink-muted hover:bg-panel-alt" onclick={() => dialog.close()} aria-label={t('关闭', 'Close')}><X size={18} /></button>
    </div>
    <p class="mt-2 text-[12px] leading-relaxed text-ink-muted">
      {t('输入城市名或拼音。仅将搜索词和所选城市的坐标发给 Open-Meteo，不读取设备定位。',
        'Search by city name. Only your query and the selected city’s coordinates are sent to Open-Meteo. Device location is never requested.')}
    </p>
    <form class="mt-4 flex gap-2" onsubmit={submit}>
      <input type="search" bind:this={input} bind:value={query} oninput={resetSearch} maxlength="64" minlength="2" required
        class="min-w-0 flex-1 rounded-lg border border-border bg-panel-alt px-3 py-2 text-[13px] outline-none"
        placeholder={t('例如 杭州、Chengdu', 'e.g. London, Chengdu')} aria-label={t('城市名', 'City name')} />
      <button type="submit" disabled={query.trim().length < 2 || status === 'pending'}
        class="wd-btn-glass-pri inline-flex items-center gap-1.5 rounded-lg px-3 text-[13px] disabled:opacity-45">
        {#if status === 'pending'}<LoaderCircle class="motion-safe:animate-spin" size={14} />{:else}<Search size={14} />{/if}{t('搜索', 'Search')}
      </button>
    </form>
    <div aria-live="polite" class="my-3 space-y-1 text-[12px] text-ink-muted">
      {#if status === 'none'}{t('没有找到这个城市，试试拼音或英文名。', 'No matches. Try another spelling.')}
      {:else if status === 'error'}{t('搜索失败，请检查网络后重试。', 'Search failed. Check your connection and retry.')}
      {:else if status === 'pending'}{t('搜索中…', 'Searching…')}
      {:else if !query && city}
        <div class="flex items-center justify-between gap-2 rounded-lg bg-panel-alt p-2.5">
          <span>{city.name} · {city.region}</span>
          <button type="button" class="shrink-0 text-accent" disabled={live?.pending} onclick={() => { dialog.close(); retry(); }}>{t('刷新天气', 'Refresh')}</button>
        </div>
      {/if}
      {#each results as place}
        <button type="button" class="flex w-full items-center justify-between gap-2 rounded-lg bg-panel-alt p-2.5 text-left hover:bg-accent-soft" onclick={() => choose(place)}>
          <span class="text-[13px] font-semibold text-ink">{place.name}</span><span class="text-right">{place.region}</span>
        </button>
      {/each}
    </div>
    <div class="flex flex-wrap items-center justify-between gap-2 border-t border-border pt-3 text-[11px] text-ink-muted">
      <span><a class="hover:underline" href="https://open-meteo.com/" target="_blank" rel="noopener noreferrer">Open-Meteo</a> · <a class="hover:underline" href="https://creativecommons.org/licenses/by/4.0/" target="_blank" rel="noopener noreferrer">CC BY 4.0</a> · °C</span>
      <button type="button" class="text-accent hover:underline" onclick={() => choose(null)}>{city ? t('清除城市，使用示例', 'Clear city & use demo') : t('体验离线示例', 'Try offline demo')}</button>
    </div>
  </dialog>
</div>

<style>
  .weather {
    container-type: inline-size;
    position: relative;
    display: flex;
    flex: 1;
    min-width: 0;
    background: var(--bank);
    color: var(--paper);
    font-variant-numeric: tabular-nums;
    user-select: none;
  }
  button:not(:disabled) { cursor: pointer; }
  .postcard {
    --graph: clamp(68px, 25cqw, 114px);
    --clock: clamp(52px, 18cqw, 78px);
    --footer: calc(var(--clock) + var(--graph));
    --gutter: min(6.3cqw, 32px);
    position: relative;
    isolation: isolate;
    flex: 1;
    min-height: calc(clamp(242px, 101cqw, 464px) + var(--clock));
  }
  .postcard.floating { min-height: 0; }
  canvas {
    position: absolute;
    width: 100%;
    height: calc(100% - var(--footer) + 2px);
    image-rendering: pixelated;
    pointer-events: none;
  }
  .postcard::after {
    content: '';
    position: absolute;
    inset: 0 0 auto;
    height: 40%;
    pointer-events: none;
    background: radial-gradient(ellipse 31% 76% at 10% 24%, #06152940, transparent);
  }
  .caption, .temperature {
    z-index: 1;
    position: absolute;
    top: min(5.4cqw, 25px);
  }
  .caption {
    left: var(--gutter);
    max-width: 46%;
    text-shadow: 0 1px 2px #10142ca8, 0 1px 8px #10142c88;
    font-size: clamp(14px, 5cqw, 24px);
    font-weight: 550;
    line-height: 1.18;
  }
  .caption button {
    display: flex;
    gap: .16em;
    align-items: center;
    max-width: 100%;
    text-shadow: inherit;
    border-radius: 5px;
    text-align: left;
  }
  .caption button:hover:not(:disabled), .credit:hover { text-decoration: underline; text-underline-offset: 3px; }
  .caption button:focus-visible { outline-color: currentColor; }
  .condition { margin-top: .32em; font-size: clamp(11px, 3.5cqw, 16px); font-weight: 500; }
  .credit { display: block; width: fit-content; margin-top: .3em; font-size: clamp(9px, 2.35cqw, 11px); font-weight: 500; }
  .temperature { right: var(--gutter); pointer-events: none; }
  .condition { pointer-events: none; }
  .timeline, .waiting {
    position: absolute;
    inset: auto 0 0;
    height: var(--graph);
    background: var(--bank);
  }
  .waiting {
    display: flex;
    align-items: center;
    justify-content: center;
    flex-wrap: wrap;
    gap: 8px;
    font-size: clamp(12px, 3.5cqw, 16px);
  }
  .waiting button, .restore { display: inline-flex; align-items: center; gap: 4px; }
  .restore {
    position: absolute;
    bottom: calc(100% + var(--clock) + 8px);
    z-index: 2;
    right: var(--gutter);
    padding: 4px 8px;
    font-size: 11px;
    border-radius: 100px;
    background: color-mix(in srgb, var(--bank) 88%, transparent);
    color: var(--paper);
    box-shadow: 0 0 0 1px #ffffff2b;
  }
  .chart { position: absolute; inset: 0 var(--gutter); }
  .chart input[type='range'] {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    margin: 0;
    padding: 0;
    opacity: 0;
    appearance: none;
    touch-action: pan-y;
    cursor: ew-resize;
  }
  /* Keep the native slider thumb aligned with the 24 column centers. */
  .chart input::-webkit-slider-thumb { appearance: none; width: calc(100% / 24); height: 100%; }
  .chart:has(input:focus-visible) { outline: 1px dashed var(--paper); outline-offset: -2px; }
  .time {
    position: absolute;
    top: 4%;
    white-space: nowrap;
    left: clamp(3em, var(--position), 100% - 3em);
    transform: translateX(-50%);
    font-size: clamp(11px, 3.6cqw, 16px);
    line-height: 1.15;
  }
  .time.english { left: clamp(3.9em, var(--position), 100% - 3.9em); }
  @container (max-width: 214px) {
    .postcard { --clock: 80px; }
    .restore { padding: 4px; font-size: 10px; }
  }
  .bars { position: absolute; inset: 24% 0 26%; display: flex; align-items: end; }
  .column { flex: 1; height: 100%; display: flex; align-items: end; justify-content: center; }
  .bar { width: 60%; background: var(--future); }
  .past .bar { background: var(--past); }
  .chosen .bar { height: 2px !important; background: var(--paper); }
  .adjacent .bar { mask-image: repeating-conic-gradient(#000 0 25%, transparent 0 50%); mask-size: 3px 3px; }
  .marker {
    position: absolute;
    width: clamp(15px, 7.4cqw, 35px);
    bottom: 20%;
    left: var(--position);
    transform: translateX(-50%);
    filter: drop-shadow(0 0 2px var(--bank));
    color: color-mix(in srgb, var(--tint) 45%, var(--paper));
  }
  .axis {
    position: absolute;
    inset: auto 0 5%;
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    font-size: clamp(10px, 2.8cqw, 13px);
    line-height: 1.3;
    color: color-mix(in srgb, var(--past) 75%, var(--paper));
  }
  .axis span { padding-left: 1.4%; }
  @media (prefers-reduced-motion: no-preference) {
    .time, .marker { transition: left 85ms ease-out; }
    .weather, .timeline { transition: background-color 180ms; }
    .bar { transition: background-color 170ms; }
  }
</style>
