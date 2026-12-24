<script lang="ts">
  import { onDestroy } from 'svelte';
  import { Check, LoaderCircle, LocateFixed, RefreshCw, Search, Trash2, X } from 'lucide-svelte';
  import { api } from '../../lib/api';
  import { locateWeatherCity } from '../../lib/weather-location';
  import {
    CITY_LIMIT, cityKey, localCities, removeCity, searchCities, selectCity,
    type WeatherCities, type WeatherCity,
  } from '../../lib/weather';

  let { saved, en, pending, onChange, onRefresh }: {
    saved: WeatherCities;
    en: boolean;
    pending: boolean;
    onChange: (locations: WeatherCities) => void;
    onRefresh: () => void;
  } = $props();
  const t = (zh: string, english: string) => en ? english : zh;
  const title = $derived(saved.cities.length ? t('切换城市', 'Switch city') : t('选择城市', 'Choose city'));
  const full = $derived(saved.cities.length >= CITY_LIMIT);
  let dialog: HTMLDialogElement;
  let input: HTMLInputElement;
  let query = $state('');
  let results = $state.raw<WeatherCity[] | null>(null);
  let status = $state<'idle' | 'pending' | 'error' | 'locating' | 'unavailable' | 'full'>('idle');
  let confirming = $state(false);
  let search: AbortController | undefined;
  // A local result is selectable while typing, even on a slow connection.
  const matches = $derived(results ?? localCities(query, en));

  function resetSearch() {
    search?.abort();
    results = null;
    status = 'idle';
    confirming = false;
  }
  export function open() {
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
      status = 'idle';
    } catch {
      if (!controller.signal.aborted) status = 'error';
    }
  }
  async function locate() {
    resetSearch();
    const controller = new AbortController();
    search = controller;
    const before = saved;
    status = 'locating';
    const place = await locateWeatherCity(api.locateWeatherCity, en, controller.signal);
    if (controller.signal.aborted || !dialog.open) return;
    if (before !== saved) {
      resetSearch();
      return;
    }
    if (!place) status = 'unavailable';
    else if (full && !saved.cities.some(c => cityKey(c) === cityKey(place))) status = 'full';
    else choose(place);
  }
  function choose(place: WeatherCity) {
    dialog.close();
    onChange(selectCity(saved, place));
  }
  function clear() {
    if (saved.cities.length > 1 && !confirming) {
      confirming = true;
      return;
    }
    dialog.close();
    onChange({ cities: [], active: 0 });
  }
  onDestroy(() => search?.abort());
</script>

<dialog bind:this={dialog} onclose={resetSearch} aria-label={title}
  class="m-auto w-[min(420px,94vw)] max-h-[94vh] overflow-auto rounded-2xl border border-border-strong bg-panel p-4 text-ink shadow-2xl backdrop:bg-black/45 backdrop:backdrop-blur-sm sm:p-5">
  <div class="flex items-center justify-between gap-2">
    <h3 class="text-[16px] font-semibold">{title}</h3>
    <button type="button" class="rounded-lg p-1 text-ink-muted hover:bg-panel-alt" onclick={() => dialog.close()} aria-label={t('关闭', 'Close')}><X size={18} /></button>
  </div>
  <form class="mt-3 flex gap-2" onsubmit={submit}>
    <input type="search" bind:this={input} bind:value={query} oninput={resetSearch} maxlength="64" minlength="2" required
      class="min-w-0 flex-1 rounded-lg border border-border bg-panel-alt px-2.5 py-2 text-[13px] outline-none focus:border-accent"
      placeholder={t('城市名、省市或拼音', 'City name or pinyin')} aria-label={t('城市名', 'City name')} />
    <button type="submit" disabled={query.trim().length < 2 || status === 'pending'}
      class="wd-btn-glass-pri inline-flex items-center gap-1.5 rounded-lg px-3 text-[13px] disabled:opacity-45">
      {#if status === 'pending'}<LoaderCircle class="motion-safe:animate-spin" size={14} />{:else}<Search size={14} />{/if}{t('搜索', 'Search')}
    </button>
  </form>
  <div aria-live="polite" class="my-3 space-y-1.5 text-[12px] text-ink-muted">
    {#if query.trim()}
      {#each matches as place (cityKey(place))}
        {@const known = saved.cities.some(c => cityKey(c) === cityKey(place))}
        <button type="button" disabled={full && !known} class="flex w-full items-center justify-between gap-2 rounded-lg bg-panel-alt p-2.5 text-left hover:bg-accent-soft disabled:opacity-60" onclick={() => choose(place)}>
          <span class="text-[13px] font-semibold text-ink">{place.name}</span><span class="text-right">{place.region}</span>
        </button>
      {/each}
      {#if full && matches.length}
        <p>{t('常用城市已满，请清空搜索框，移除一个城市后再添加。', 'Clear the search and remove a saved city to add a new one.')}</p>
      {/if}
      {#if status === 'error'}<p>{t('搜索失败，请检查网络后重试。', 'Search failed. Check your connection and retry.')}</p>
      {:else if status === 'pending'}<p>{t('正在搜索更多地点…', 'Searching for more places…')}</p>
      {:else if results && !results.length}<p>{t('没有找到这个城市，试试拼音或英文名。', 'No matches. Try another spelling.')}</p>{/if}
    {:else}
      <button type="button" disabled={status === 'locating'} onclick={locate}
        class="flex w-full items-center gap-2 rounded-lg bg-accent-soft px-2.5 py-2 text-[13px] font-semibold text-accent hover:bg-accent/20 disabled:opacity-70">
        {#if status === 'locating'}
          <LoaderCircle class="motion-safe:animate-spin" size={15} />{t('正在定位城市…', 'Locating city…')}
        {:else}
          <LocateFixed size={15} />{saved.cities.length ? t('重新定位城市', 'Locate again') : t('自动定位城市', 'Locate my city')}
        {/if}
      </button>
      {#if status === 'unavailable'}
        <p>{t('未能确定城市，请手动搜索或重试。', 'City unavailable. Search manually or retry.')}</p>
      {:else if status === 'full'}
        <p>{t('常用城市已满，请移除一个城市后再定位。', 'Remove a saved city to add your current location.')}</p>
      {/if}
    {/if}
    {#if !query.trim() && saved.cities.length}
      <div class="flex items-center justify-between gap-2">
        <span>{t('常用城市', 'Saved cities')} · {saved.cities.length}/{CITY_LIMIT}</span>
        <button type="button" class="inline-flex items-center gap-1 text-accent disabled:opacity-50" disabled={pending} onclick={() => { dialog.close(); onRefresh(); }}><RefreshCw size={12} />{t('刷新天气', 'Refresh')}</button>
      </div>
      {#each saved.cities as place, index (cityKey(place))}
        {@const selected = saved.active === index}
        {@const label = `${t('移除', 'Remove')} ${place.name} · ${place.region}`}
        <div class="flex items-center gap-1 rounded-lg pr-1 {selected ? 'bg-accent-soft' : 'bg-panel-alt'}">
          <button type="button" class="flex min-w-0 flex-1 items-center gap-2 rounded-lg p-2 text-left hover:bg-accent-soft" aria-pressed={selected} onclick={() => choose(place)}>
            <span class="w-3.5 shrink-0 text-accent">{#if selected}<Check size={14} strokeWidth={3} />{/if}</span>
            <span class="text-[13px] font-semibold text-ink">{place.name}</span>
            <span class="ml-auto text-right">{place.region}</span>
          </button>
          <button type="button" class="shrink-0 rounded-md p-2 hover:bg-panel hover:text-red-400" title={label} aria-label={label}
            onclick={() => { resetSearch(); onChange(removeCity(saved, index)); }}><Trash2 size={14} /></button>
        </div>
      {/each}
    {/if}
  </div>
  <p class="mb-2 text-[11px] leading-relaxed text-ink-muted">
    {t('定位按公网 IP 估算城市（IPIP 或 IP.SB），代理可能影响结果。输入时本地匹配，点搜索发送关键词到 Open-Meteo，查询天气只发送城市坐标。',
      'IPIP or IP.SB estimates your city from your public IP. A VPN may change the result. Typing stays local. Open-Meteo receives your search on submit and city coordinates for forecasts.')}
  </p>
  <div class="flex flex-wrap items-center justify-between gap-2 border-t border-border pt-2.5 text-[11px] text-ink-muted">
    <span><a class="hover:underline" href="https://open-meteo.com/" target="_blank" rel="noopener noreferrer">Open-Meteo</a> · <a class="hover:underline" href="https://creativecommons.org/licenses/by/4.0/" target="_blank" rel="noopener noreferrer">CC BY 4.0</a> · °C</span>
    {#if confirming}
      <span class="flex gap-2"><button type="button" onclick={() => confirming = false}>{t('取消', 'Cancel')}</button><button type="button" class="text-red-400" onclick={clear}>{t('确认清空全部城市', 'Clear all cities')}</button></span>
    {:else}
      <button type="button" class="text-accent hover:underline" onclick={clear}>{saved.cities.length ? t('清除城市，使用示例', 'Clear cities & use demo') : t('体验离线示例', 'Try offline demo')}</button>
    {/if}
  </div>
</dialog>

<style>
  button:not(:disabled) { cursor: pointer; }
  dialog { overflow-wrap: anywhere; }
</style>
