<script lang="ts">
  import { onMount } from 'svelte';
  import { prefersReducedMotion } from 'svelte/motion';
  import { ChevronDown, ChevronLeft, ChevronRight, LoaderCircle, LocateFixed, Pause, Play, Plus, RefreshCw } from 'lucide-svelte';
  import { appStore } from '../../lib/stores/app.svelte';
  import type { DashboardWidgetItem } from '../../lib/types';
  import {
    cityKey, conditionAt, decodeCities, encodeCities, exampleDay, hourScene, solarTime, watchForecast,
    type LiveWeather, type WeatherCities,
  } from '../../lib/weather';
  import { sceneColors, weatherArt } from '../../lib/weather-art';
  import { cityScenery } from '../../lib/weather-scenery';
  import PixelDigits from './PixelDigits.svelte';
  import WeatherClock from './WeatherClock.svelte';
  import WeatherGrip from './WeatherGrip.svelte';
  import WeatherCityPicker from './WeatherCityPicker.svelte';

  let { widget, editing, accent, floating = false, onCityChange }: {
    widget: DashboardWidgetItem;
    editing: boolean;
    accent: string;
    floating?: boolean;
    onCityChange?: (target: string) => void;
  } = $props();
  const en = $derived(appStore.settings.language === 'en-US');
  const t = (zh: string, english: string) => en ? english : zh;
  // The dashboard and floating WebView share this device preference. It is
  // independent of the city list, so changing it never starts a forecast request.
  const motionKey = 'windeck_weather_motion';
  function readMotion() {
    try {
      const value = localStorage.getItem(motionKey);
      return value === 'play' ? true : value === 'pause' ? false : null;
    } catch { return null; }
  }
  let override = $state(readMotion());
  const motion = $derived(override ?? !prefersReducedMotion.current);
  const motionLabel = $derived(motion ? t('暂停天气动画', 'Pause weather animation') : t('播放天气动画', 'Play weather animation'));
  const motionHint = $derived(override === null && !motion
    ? t('已跟随系统暂停。点击只播放天气动画。', 'Paused by your system settings. Play weather animation only.')
    : motionLabel);

  function toggleMotion() {
    const next = !motion;
    // Returning to the system default also restores live OS preference changes.
    override = next === !prefersReducedMotion.current ? null : next;
    try {
      if (override === null) localStorage.removeItem(motionKey);
      else localStorage.setItem(motionKey, override ? 'play' : 'pause');
    } catch { /* Storage may be blocked. The current window still works. */ }
  }
  onMount(() => {
    function sync(event: StorageEvent) {
      if (event.key === motionKey || event.key === null) override = readMotion();
    }
    window.addEventListener('storage', sync);
    return () => window.removeEventListener('storage', sync);
  });

  const target = $derived(widget.target);
  const saved = $derived(decodeCities(target));
  const city = $derived(saved.cities[saved.active]);
  let picker: WeatherCityPicker;
  let lake = $state<HTMLCanvasElement>();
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
  const follow = $derived(!!city && hover === null && pinned === null);
  const now = $derived(follow ? live?.current : null);
  const scenery = $derived(cityScenery(city));
  const scene = $derived({
    scenery,
    decoration: appStore.decoration,
    ...hourScene(day ?? exampleDay, day ? hour : 22, now, follow ? live?.minute : 0),
    place: city ? `${cityKey(city)}/${day?.date ?? ''}` : 'demo',
  });
  const colors = $derived(sceneColors(scene));
  const reading = $derived(now ?? day?.hours[hour]);
  const temperature = $derived(reading ? Math.round(reading.temperature) : null);
  const condition = $derived(day ? conditionAt(day, hour, en, now, scene) : '');
  const details = $derived(`${reading?.temperature} °C` + (now?.apparent != null
    ? ` · ${t('体感', 'Feels like')} ${now.apparent} °C` : ''));
  const sampleTime = $derived(now ? `${t('模型估算', 'Model estimate')} ${now.time}` : '');
  const name = $derived(widget.customTitle || city?.name || t('选择城市', 'Choose city'));
  const region = $derived(city?.region.split(' · ')[0].replace(/市$/, ''));
  const clock = $derived(solarTime(hour * 60 + (now && live ? live.minute : 0)));
  const mode = $derived(now ? t('当前', 'Now') : t('预报', 'Forecast'));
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

  function saveCities(locations: WeatherCities) {
    const target = encodeCities(locations);
    if (target === widget.target) return;
    if (onCityChange) onCityChange(target);
    else void appStore.updateDashboardWidget(widget.id, { target });
  }

  function nextIndex(step: number) {
    return (saved.active + step + saved.cities.length) % saved.cities.length;
  }

  function stepCity(step: number) {
    saveCities({ ...saved, active: nextIndex(step) });
  }
</script>

<div class="weather" data-no-i18n style:--bank={colors[0]} style:--paper={colors[6]} style:--past={colors[4]} style:--future={colors[2]}
  style:--tint={widget.accent === 'auto' ? colors[6] : accent}>
  <div class="postcard" class:floating>
    <canvas bind:this={lake} use:weatherArt={{ ...scene, motion }} aria-hidden="true"></canvas>
    {#if !editing && (appStore.inTauri || floating)}
      <WeatherGrip {floating} {en} />
    {/if}
    <div class="caption">
      <button type="button" disabled={editing} onclick={() => picker.open()}
        title={city ? `${city.name} · ${city.region}` : t('选择城市', 'Choose city')}
        aria-label={city ? `${city.name} · ${city.region} · ${t('切换城市', 'Switch city')}` : t('选择城市', 'Choose city')}>
        <span class="truncate">{name}</span>
        {#if !widget.customTitle && city?.region.includes(' · ') && region !== name && region}
          <span class="region truncate">{region}</span>
        {/if}
        <ChevronDown size="0.8em" class="shrink-0" />
      </button>
      {#if day}
        <div class="condition">
          {#if !city}{t('示例', 'Demo')}{' · '}{:else if widget.customTitle}<span class="block truncate">{city.name}</span>{/if}{condition}
          {#if now?.apparent != null}<span class="feels">{t('体感', 'Feels like')} {Math.round(now.apparent)}°</span>{/if}
        </div>
        {#if city}
          <a href="https://open-meteo.com/" target="_blank" rel="noreferrer noopener" class="credit"
            title={sampleTime || undefined}>
            Open-Meteo{now ? t(' · 模型估算', ' · Model') : ''}{#if now}<span class="sample">{' '}{now.time}</span>{/if}
          </a>
        {/if}
      {/if}
    </div>
    {#if !editing}
      <div class="lake-controls">
        <button type="button" class="motion" title={motionHint} aria-label={motionLabel} onclick={toggleMotion}>
          {#if motion}
            <Pause size={13} fill="currentColor" />
          {:else}
            <Play size={13} fill="currentColor" /><span>{t('播放动画', 'Play')}</span>
          {/if}
        </button>
        {#if city}
          <div class="city-switch">
            {#if saved.cities.length > 1}
              {@const prevCity = saved.cities[nextIndex(-1)]}
              {@const nextCity = saved.cities[nextIndex(1)]}
              {@const prev = `${t('上一城市', 'Previous city')} · ${prevCity.name} · ${prevCity.region}`}
              {@const next = `${t('下一城市', 'Next city')} · ${nextCity.name} · ${nextCity.region}`}
              <button type="button" aria-label={prev} title={prev} onclick={() => stepCity(-1)}><ChevronLeft size={15} /></button>
              <button type="button" aria-label={t('切换城市', 'Switch city')} title={t('切换城市', 'Switch city')} onclick={() => picker.open()}>{saved.active + 1} / {saved.cities.length}</button>
              <button type="button" aria-label={next} title={next} onclick={() => stepCity(1)}><ChevronRight size={15} /></button>
            {:else}
              <button type="button" class="add" onclick={() => picker.open()}><Plus size={13} />{t('添加城市', 'Add city')}</button>
            {/if}
          </div>
        {/if}
      </div>
    {/if}
    <WeatherClock {en} {lake} {editing} />
    {#if day && temperature !== null}
      <div class="temperature" title={details} role="img" aria-label={details}>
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
          <div class="timings" class:english={en}>
            {#if day.sunrise !== null && day.sunset !== null}
              {#each [day.sunrise, day.sunset] as event, index}
                {@const label = index ? t('日落', 'Sunset') : t('日出', 'Sunrise')}
                <span class="event">
                  <span class="sr-only">{label} </span>
                  <svg viewBox="0 0 16 16" fill="currentColor" shape-rendering="crispEdges" aria-hidden="true">
                    <path d="M1 13h14v1H1zM3 12v-2h1V9h1V8h6v1h1v1h1v2zM0 10h2v1H0zM14 10h2v1h-2zM2 6h2v2H2zM12 6h2v2h-2z" />
                    <path transform={index ? 'translate(0 7) scale(1 -1)' : undefined} d="M7 0h2v1h1v1h1v2H9v3H7V4H5V2h1V1h1z" />
                  </svg>
                  {solarTime(event)}
                </span>
              {/each}
            {/if}
            <div class="time">{mode} {clock}</div>
          </div>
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
              {:else if !scene.sunUp}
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
            aria-valuetext="{mode} {clock} · {details} · {condition}"
            title={day.sunrise !== null && day.sunset !== null
              ? `${t('日出', 'Sunrise')} ${solarTime(day.sunrise)} · ${t('日落', 'Sunset')} ${solarTime(day.sunset)} · ${t('城市当地时间', 'City local time')}`
              : undefined}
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

  <WeatherCityPicker bind:this={picker} {saved} {en} pending={!!live?.pending} onChange={saveCities} onRefresh={retry} />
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
  .region { font-size: .6em; margin: .22em 0 0 .18em; opacity: .9; }
  .condition { margin-top: .32em; font-size: clamp(11px, 3.5cqw, 16px); font-weight: 500; }
  .feels { display: inline-block; margin-left: .55em; font-size: .9em; }
  .credit { display: block; width: fit-content; margin-top: .3em; font-size: clamp(9px, 2.35cqw, 11px); font-weight: 500; }
  .lake-controls {
    position: absolute;
    z-index: 2;
    right: var(--gutter);
    bottom: calc(var(--footer) + 8px);
    display: flex;
    gap: 5px;
  }
  .city-switch, .lake-controls .motion {
    display: flex;
    border: 1px solid color-mix(in srgb, var(--paper) 30%, transparent);
    border-radius: 6px;
    background: color-mix(in srgb, var(--bank) 86%, transparent);
    font-size: 11px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .lake-controls button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 3px;
    height: 24px;
    min-width: 26px;
    border-radius: 5px;
  }
  .lake-controls button.motion { min-width: 28px; height: 26px; padding: 0 6px; }
  .city-switch button.add { padding: 0 8px; }
  .lake-controls button:hover, .lake-controls button:focus-visible { background: var(--paper); color: var(--bank); }
  @container (max-width: 309px) {
    .motion span { display: none; }
  }
  .temperature { right: var(--gutter); }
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
    bottom: calc(100% + var(--clock) + 40px);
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
  .timings {
    --pad: 3em;
    position: absolute;
    inset: 0 0 auto;
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 24%;
    white-space: nowrap;
    font-size: clamp(11px, 3.6cqw, 16px);
    line-height: 1.15;
  }
  .timings.english { --pad: 3.9em; }
  .event {
    display: flex;
    align-items: center;
    gap: .3em;
    font-size: clamp(10px, 2.9cqw, 13px);
    color: color-mix(in srgb, var(--past) 60%, var(--paper));
  }
  .event svg { width: 1.15em; }
  @container (max-width: 275px) {
    .sample { display: none; }
  }
  .time {
    position: absolute;
    left: clamp(var(--pad), var(--position), 100% - var(--pad));
    transform: translateX(-50%);
  }
  .event ~ .time {
    --edge: min(50%, var(--pad) + 4.25em);
    left: clamp(var(--edge), var(--position), 100% - var(--edge));
  }
  @container (max-width: 214px) {
    .event { gap: .1em; }
    .event svg { width: 1em; }
    .timings.english .time { font-size: 10px; }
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
