<script lang="ts">
  import { onDestroy, tick } from 'svelte';
  import { LoaderCircle, LocateFixed, X } from 'lucide-svelte';
  import { api } from '../../lib/api';
  import { appStore } from '../../lib/stores/app.svelte';
  import { LIVE_WIDGET_CATALOG } from '../../lib/widgets';
  import { encodeCity, exampleDay, hourScene, localCities } from '../../lib/weather';
  import { locateWeatherCity } from '../../lib/weather-location';
  import { cityScenery } from '../../lib/weather-scenery';
  import { weatherArt } from '../../lib/weather-art';

  let { intro = false }: { intro?: boolean } = $props();
  const en = $derived(appStore.settings.language === 'en-US');
  const t = (zh: string, english: string) => en ? english : zh;
  let locating = $state.raw<AbortController | null>(null);
  const exists = () => appStore.dashboardLayout.widgets.some(w => w.kind === 'weather');
  onDestroy(() => locating?.abort());

  async function add(online: boolean) {
    if (exists() || (online && locating)) return;
    locating?.abort();
    locating = null;
    let target = '';
    if (online) {
      const request = new AbortController();
      locating = request;
      const city = await locateWeatherCity(api.locateWeatherCity, en, request.signal);
      if (request.signal.aborted) return;
      locating = null;
      if (exists()) return;
      if (city) target = encodeCity(city);
    }
    const item = LIVE_WIDGET_CATALOG.find(item => item.kind === 'weather')!;
    const ok = await appStore.addDashboardWidget({
      kind: 'weather', target, size: item.defaultSize, accent: item.defaultAccent, toastLabel: item.label,
    });
    if (!ok) return;
    appStore.weatherIntro = false;
    if (online && !target) {
      appStore.pushToast('warn', t('未能定位，已显示离线示例。点「选择城市」可重试或手动搜索。',
        'Could not locate your city. Select Choose city to retry or search.'));
    }
    if (intro) {
      await tick();
      document.querySelector('.weather')?.scrollIntoView({ block: 'center' });
    }
  }
</script>

{#snippet actions()}
  <button type="button" class="cursor-pointer rounded-md py-1 text-ink-muted hover:text-accent"
    onclick={() => void add(false)}>{t('离线添加', 'Add offline')}</button>
  <button type="button" disabled={!!locating} onclick={() => void add(true)}
    class="inline-flex cursor-pointer items-center gap-1.5 rounded-full border border-accent/45 bg-accent-soft px-2.5 py-1 font-medium text-accent hover:bg-accent hover:text-white disabled:cursor-wait"
    title={t('通过 IPIP 或 IP.SB 估算一次城市，使用 Open-Meteo 获取天气', 'One IP lookup using IPIP or IP.SB, then Open-Meteo weather')}>
    {#if locating}
      <LoaderCircle size={13} class="motion-safe:animate-spin" />{t('正在定位…', 'Locating…')}
    {:else}
      <LocateFixed size={13} />{t('添加并自动定位', 'Add & locate')}
    {/if}
  </button>
{/snippet}

{#if intro}
  <div class="wd-glass-card relative flex flex-wrap items-center gap-x-4 gap-y-2 rounded-2xl p-3 pr-10" data-no-i18n>
    <canvas class="h-16 w-28 shrink-0 rounded-lg" style="image-rendering:pixelated" aria-hidden="true"
      use:weatherArt={{ ...hourScene(exampleDay, 19), place: 'preview', motion: false, scenery: cityScenery(localCities('上海', false)[0]) }}></canvas>
    <div class="min-w-44 flex-1">
      <div class="text-sm font-semibold text-ink">{t('把你所在城市的像素天气放到首页', 'See your city in Pixel Weather')}</div>
      <p class="mt-1 text-xs leading-relaxed text-ink-muted">
        {t('通过公网 IP 估算一次城市，显示当地风景和逐小时预报。可随时手动切换。',
           'Estimate your city once by public IP for local scenery and hourly forecasts. You can switch cities anytime.')}
      </p>
    </div>
    <div class="ml-auto flex items-center gap-3 text-xs">{@render actions()}</div>
    <button type="button" class="absolute top-2 right-2 cursor-pointer rounded-full p-1.5 text-ink-subtle hover:bg-panel-alt hover:text-ink"
      aria-label={t('关闭天气推荐', 'Dismiss weather suggestion')} onclick={() => appStore.weatherIntro = false}><X size={14} /></button>
  </div>
{:else}
  <div class="flex w-full flex-wrap items-center justify-between gap-2" data-no-i18n>{@render actions()}</div>
{/if}
