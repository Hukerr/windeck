<script lang="ts">
  import { onMount } from 'svelte';
  import { CheckCircle2, ExternalLink, Globe, Loader2, RefreshCw } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { appStore } from '../../lib/stores/app.svelte';
  import type { DefaultBrowserSnapshot } from '../../lib/types';

  const en = $derived(appStore.settings.language === 'en-US');
  let snapshot = $state<DefaultBrowserSnapshot | null>(null);
  let loading = $state(false);
  let opening = $state<string | null>(null);
  let error = $state('');
  let revision = 0;

  const shared = $derived(
    snapshot?.http?.browserId && snapshot.http.browserId === snapshot.https?.browserId
      ? snapshot.http
      : null,
  );
  const browsers = $derived.by(() => {
    const choices = snapshot?.browsers ?? [];
    if (!shared) return choices;
    return [...choices].sort((a, b) => Number(b.id === shared?.browserId) - Number(a.id === shared?.browserId));
  });

  async function refresh() {
    if (!appStore.inTauri || document.hidden) return;
    const request = ++revision;
    loading = true;
    try {
      const result = await api.getDefaultBrowserSnapshot();
      if (request !== revision) return;
      snapshot = result;
      error = '';
    } catch (err) {
      if (request !== revision) return;
      snapshot = null;
      error = formatApiError(err);
    } finally {
      if (request === revision) loading = false;
    }
  }

  async function openSettings(id: string | null) {
    if (!appStore.inTauri || opening !== null) return;
    opening = id ?? 'all';
    try {
      // Opening Settings is not a successful change. Only refresh can update the badges.
      await api.openDefaultBrowserSettings(id);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      opening = null;
    }
  }

  onMount(() => {
    if (!appStore.inTauri) return;
    void refresh();
    window.addEventListener('focus', refresh);
    document.addEventListener('visibilitychange', refresh);
    return () => {
      revision++;
      window.removeEventListener('focus', refresh);
      document.removeEventListener('visibilitychange', refresh);
    };
  });
</script>

<section class="rounded-xl border border-border bg-panel p-5 text-ink" data-no-i18n>
  <div class="flex flex-wrap items-center justify-between gap-3">
    <div class="flex min-w-0 items-center gap-3">
      <div class="grid size-11 shrink-0 place-items-center rounded-xl bg-accent-soft text-accent">
        <Globe size={24} />
      </div>
      <div class="min-w-0" aria-live="polite">
        <h3 class="text-[13px] font-medium text-ink-muted">{en ? 'Default browser' : '默认浏览器'}</h3>
        {#if shared}
          <div class="flex flex-wrap items-center gap-x-2">
            <strong class="break-words text-[18px] font-semibold">{shared.name}</strong>
            <span class="text-[11.5px] text-ink-subtle">HTTP · HTTPS</span>
          </div>
        {:else if snapshot}
          <div class="mt-1 flex flex-wrap gap-x-5 gap-y-1 text-[14px] font-semibold">
            {#each ['http', 'https'] as protocol}
              {@const handler = protocol === 'http' ? snapshot.http : snapshot.https}
              <span class="break-words">
                <span class="mr-1 text-[11.5px] font-medium text-ink-subtle">{protocol.toUpperCase()}</span>
                {handler?.name ?? (en ? 'Unknown' : '未识别')}
              </span>
            {/each}
          </div>
        {:else if !appStore.inTauri}
          <p class="text-[13px]">{en ? 'Open WinDeck on Windows to see your browsers.' : '请在 WinDeck 桌面端查看和选择浏览器。'}</p>
        {:else if loading}
          <p class="text-[13px]">{en ? 'Reading Windows settings…' : '正在读取 Windows 设置…'}</p>
        {:else if error}
          <p role="alert" class="text-[13px] text-warn">{error}</p>
        {/if}
      </div>
    </div>
    <button
      type="button"
      class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12.5px] hover:border-accent/50 disabled:cursor-default disabled:opacity-50"
      onclick={refresh}
      disabled={!appStore.inTauri || loading}
    >
      <RefreshCw size={14} class={loading ? 'animate-spin' : ''} />
      {en ? 'Refresh' : '刷新'}
    </button>
  </div>

  <div class="mt-4 border-t border-border pt-4">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <h4 class="text-[14px] font-semibold">{en ? 'Choose a browser' : '选择浏览器'}</h4>
      <button
        type="button"
        class="inline-flex cursor-pointer items-center gap-1 text-[12.5px] text-accent hover:underline disabled:cursor-default disabled:opacity-50"
        onclick={() => openSettings(null)}
        disabled={!appStore.inTauri || opening !== null}
      >
        {en ? 'All default apps' : '所有默认应用'}
        <ExternalLink size={13} />
      </button>
    </div>
    <p class="mt-1 text-[12.5px] leading-relaxed text-ink-muted">
      {en
        ? 'Choose a browser, then click “Set default” in Windows Settings. WinDeck checks again when you return.'
        : '选择浏览器后，在 Windows 设置中点击「设为默认值」。返回 WinDeck 时会自动刷新。'}
    </p>
    {#if browsers.length}
      <div class="mt-3 grid grid-cols-1 gap-2.5 lg:grid-cols-2">
        {#each browsers as browser (browser.id)}
          {@const current = browser.id === shared?.browserId}
          {@const partial = snapshot?.https?.browserId === browser.id ? 'HTTPS' : snapshot?.http?.browserId === browser.id ? 'HTTP' : ''}
          <button
            type="button"
            class="flex min-w-0 items-center gap-2.5 rounded-xl border px-3.5 py-3 text-left transition-colors {current
              ? 'border-accent/60 bg-accent-soft'
              : 'cursor-pointer border-border bg-surface/60 hover:border-accent/60 hover:bg-accent-soft disabled:cursor-default disabled:opacity-60'}"
            onclick={() => openSettings(browser.id)}
            disabled={current || opening !== null}
            title={browser.name}
          >
            <span aria-hidden="true" class="grid size-8 shrink-0 place-items-center rounded-lg border border-border bg-panel text-[15px] font-semibold {current ? 'text-accent' : 'text-ink-muted'}">
              {Array.from(browser.name)[0]?.toUpperCase()}
            </span>
            <span class="min-w-0 flex-1 truncate text-[13.5px] font-medium">{browser.name}</span>
            {#if current}
              <span class="inline-flex shrink-0 items-center gap-1 text-[12px] font-medium text-accent">
                <CheckCircle2 size={14} /> {en ? 'Default' : '当前默认'}
              </span>
            {:else}
              {#if partial}
                <span class="rounded bg-accent-soft px-1.5 py-0.5 text-[11px] text-accent">{partial}</span>
              {/if}
              <span class="inline-flex shrink-0 items-center gap-1 text-[12px] text-accent">
                {en ? 'Open settings' : '前往设置'}
                {#if opening === browser.id}
                  <Loader2 size={13} class="animate-spin" />
                {:else}
                  <ExternalLink size={13} />
                {/if}
              </span>
            {/if}
          </button>
        {/each}
      </div>
    {:else if snapshot}
      <p class="mt-3 rounded-lg bg-surface p-3 text-[13px] text-ink-muted">
        {en ? 'No registered desktop browsers found. Choose one under “All default apps”.' : '未找到已注册的桌面浏览器，请在「所有默认应用」中选择。'}
      </p>
    {/if}
  </div>
</section>
