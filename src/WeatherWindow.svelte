<script lang="ts">
  import { onMount } from 'svelte';
  import { listen } from '@tauri-apps/api/event';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import WeatherWidget from './components/panels/WeatherWidget.svelte';
  import ToastHost from './components/ToastHost.svelte';
  import SeasonalTheme from './components/SeasonalTheme.svelte';
  import { api, formatApiError } from './lib/api';
  import { appStore } from './lib/stores/app.svelte';
  import type { DashboardWidgetItem } from './lib/types';
  import { resolveAccentPalette } from './lib/widgets';

  // Keep the overlay independent of the main window's navigation, polling and hotkeys.
  let widget = $state<DashboardWidgetItem | null>(null);
  let error = $state('');
  let revision = 0;
  const english = $derived(appStore.settings.language === 'en-US');

  async function load() {
    const current = ++revision;
    try {
      const [layout, settings] = await Promise.all([api.getDashboardLayout(), api.getSettings()]);
      if (current !== revision) return;
      const item = layout.widgets.find(w => w.kind === 'weather');
      if (!item) return await getCurrentWindow().close();
      appStore.settings = settings;
      appStore.applyTheme(settings.theme, settings.glassTint, settings.windowBackdrop);
      widget = item;
      error = '';
    } catch (err) {
      if (current === revision) error = formatApiError(err);
    }
  }

  async function changeCity(target: string) {
    if (!widget) return;
    if (!appStore.inTauri) {
      widget.target = target;
      return;
    }
    const current = ++revision;
    try {
      const saved = await api.setWeatherCity(widget.id, target);
      if (current === revision) widget = saved;
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
      void load();
    }
  }

  onMount(() => {
    if (!appStore.inTauri) {
      widget = { id: 'preview', kind: 'weather', target: '', size: 'md', accent: 'auto', customTitle: null, noteText: null };
      return;
    }
    const listener = listen('windeck://weather-sync', () => void load());
    void listener.then(load, err => { error = formatApiError(err); });
    return () => {
      ++revision;
      void listener.then(stop => stop(), () => {});
    };
  });
</script>

<svelte:head><title>WinDeck · {english ? 'Pixel Weather' : '像素天气'}</title></svelte:head>

<SeasonalTheme />
<main>
  {#if widget}
    {@const palette = resolveAccentPalette(widget.accent, 'weather', { isWarm: appStore.settings.glassTint === 'warm', isDark: appStore.resolvedTheme === 'dark' })}
    <WeatherWidget {widget} editing={false} floating accent={palette.solid} onCityChange={changeCity} />
  {:else if error}
    <div class="flex w-full flex-col items-center justify-center gap-3 bg-panel p-6 text-ink">
      <p>{error}</p>
      <button class="text-accent" onclick={load}>{english ? 'Retry' : '重试'}</button>
      <button onclick={() => getCurrentWindow().close()}>{english ? 'Close' : '关闭'}</button>
    </div>
  {/if}
  <ToastHost />
</main>

<style>
  main {
    display: flex;
    height: 100%;
    overflow: hidden;
    border-radius: 16px;
    position: relative;
  }
  main::after {
    content: '';
    position: absolute;
    inset: 0;
    border-radius: inherit;
    box-shadow: inset 0 0 0 1px #ffffff32, inset 0 -2px #0004;
    pointer-events: none;
    z-index: 4;
  }
</style>
