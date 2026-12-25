<script lang="ts">
  import { onDestroy } from 'svelte';
  import {
    ArrowUpCircle,
    Clock,
    RefreshCw,
    RotateCcw,
    ShieldCheck,
    X,
  } from 'lucide-svelte';
  import { api } from '../lib/api';
  import { readyAction } from '../lib/update-action';
  import { appStore } from '../lib/stores/app.svelte';
  import type { UpdateDownloadStatus } from '../lib/types';

  let liveDl = $state<UpdateDownloadStatus | null>(null);
  let pollTimer: ReturnType<typeof setInterval> | null = null;

  let status = $derived(appStore.updateStatus);
  let latest = $derived(status?.latest ?? null);
  let visible = $derived(
    !!status?.shouldShowBanner && !!latest && appStore.activeRoute !== 'settings',
  );
  let effectiveDl = $derived(liveDl ?? status?.download ?? null);
  let isDownloading = $derived(
    !!effectiveDl &&
      ['fetching_checksum', 'downloading', 'verifying'].includes(effectiveDl.phase),
  );
  let isStagedReady = $derived(!!status?.isStagedReady);
  let action = $derived(readyAction(status?.download));
  let dlPercent = $derived.by(() => {
    if (!effectiveDl || effectiveDl.totalBytes <= 0) return 0;
    return Math.min(100, Math.round((effectiveDl.downloadedBytes / effectiveDl.totalBytes) * 100));
  });

  function stopPolling() {
    if (pollTimer !== null) {
      clearInterval(pollTimer);
      pollTimer = null;
    }
  }

  $effect(() => {
    const dlPhase = status?.download.phase ?? 'idle';
    const shouldPoll =
      visible &&
      appStore.inTauri &&
      ['fetching_checksum', 'downloading', 'verifying'].includes(dlPhase);

    if (!shouldPoll) {
      stopPolling();
      liveDl = null;
      return;
    }

    if (pollTimer === null) {
      pollTimer = setInterval(() => {
        void api
          .getUpdateDownloadStatus()
          .then((st) => {
            liveDl = st;
            if (!['fetching_checksum', 'downloading', 'verifying'].includes(st.phase)) {
              stopPolling();
              void appStore.refreshUpdateOverview();
            }
          })
          .catch(() => {
            stopPolling();
          });
      }, 400);
    }
  });

  onDestroy(() => {
    stopPolling();
  });
</script>

{#if visible && latest}
  <div
    role="status"
    class="flex flex-wrap items-center justify-between gap-2 border-b px-5 py-2 text-[12px] {isStagedReady
      ? 'border-ok/30 bg-ok/10 text-ink'
      : 'border-accent/25 bg-accent-soft/75 text-ink'}"
  >
    <div class="flex min-w-0 items-center gap-2">
      {#if isStagedReady}
        <ShieldCheck size={14.5} class="shrink-0 text-ok" />
        <span class="font-medium text-ink">
          WinDeck <span class="font-mono text-ok">{latest.latestTag}</span> <span>已下载并通过校验</span>
        </span>
        <span class="hidden text-[11.5px] text-ink-subtle lg:inline">
          {#if action === 'switch'}
            · 当前为管理员模式，切换后再确认安装
          {:else if action === 'manual'}
            · 可以直接使用已下载的更新包
          {:else if status?.download.applyMode === 'nsis' && status.installMode === 'portable'}
            · 打开安装程序后可选择安装位置
          {:else}
            · 可随时重启更新
          {/if}
        </span>
      {:else if isDownloading}
        <RefreshCw size={13.5} class="shrink-0 animate-spin text-accent" />
        <span class="font-medium text-ink">
          发现新版本 <span class="font-mono text-accent">{latest.latestTag}</span>，正在后台静默预下载
        </span>
        {#if dlPercent > 0}
          <span class="rounded-full bg-panel/80 px-1.5 py-0.5 font-mono text-[10.5px] text-accent tabular-nums">
            {dlPercent}%
          </span>
        {/if}
      {:else}
        <ArrowUpCircle size={14.5} class="shrink-0 text-accent" />
        <span class="font-medium text-ink">
          发现 WinDeck 新版本 <span class="font-mono text-accent">{latest.latestTag}</span>
        </span>
        <span class="hidden text-[11.5px] text-ink-subtle lg:inline">
          · 前往设置查看更新方式
        </span>
      {/if}
    </div>

    <div class="flex flex-wrap items-center gap-1.5">
      {#if isStagedReady}
        <button
          type="button"
          onclick={() => action === 'manual' || action === 'none'
            ? appStore.navigate('settings', 'update')
            : void appStore.applyReadyUpdateNow(action === 'switch')}
          disabled={appStore.updateApplyBusy}
          class="inline-flex items-center gap-1 rounded-[7px] bg-ok px-2.5 py-1 text-[11.5px] font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
        >
          <RotateCcw size={12} class={appStore.updateApplyBusy ? 'animate-spin' : ''} />
          <span>
            {#if appStore.updateApplyBusy}
              正在处理…
            {:else if action === 'switch'}
              切换到普通权限
            {:else if action === 'manual' || action === 'none'}
              查看手动更新步骤
            {:else}
              {status?.download.applyMode === 'nsis' && status.installMode === 'portable'
                ? '打开安装程序' : '立即更新并重启'}
            {/if}
          </span>
        </button>
        <button
          type="button"
          onclick={() => appStore.navigate('settings', 'update')}
          class="rounded-[7px] border border-border bg-panel/85 px-2 py-1 text-[11.5px] text-ink-muted hover:border-border-strong hover:text-ink cursor-pointer"
        >
          更新说明
        </button>
      {:else if isDownloading}
        <button
          type="button"
          onclick={() => appStore.navigate('settings')}
          class="rounded-[7px] border border-accent/35 bg-panel/85 px-2.5 py-1 text-[11.5px] font-medium text-accent hover:bg-panel cursor-pointer"
        >
          查看进度
        </button>
      {:else}
        <button
          type="button"
          onclick={() => appStore.navigate('settings')}
          class="rounded-[7px] bg-accent px-2.5 py-1 text-[11.5px] font-medium text-accent-ink hover:opacity-90 cursor-pointer"
        >
          前往更新
        </button>
      {/if}

      <span class="mx-0.5 hidden h-3.5 w-px bg-border sm:inline-block" aria-hidden="true"></span>

      <button
        type="button"
        onclick={() => void appStore.snoozeUpdateReminder(3)}
        title="3 天内不再主动显示此横幅，顶栏与托盘仍保留安静徽章"
        class="inline-flex items-center gap-1 rounded-[7px] px-2 py-1 text-[11px] text-ink-muted hover:bg-panel/80 hover:text-ink cursor-pointer"
      >
        <Clock size={11.5} />
        <span>3 天后提醒</span>
      </button>

      <button
        type="button"
        onclick={() => void appStore.skipUpdateVersion(latest.latestTag)}
        title="跳过此版本（不再显示横幅与徽章，直到发布更新版本）"
        class="rounded-[7px] px-2 py-1 text-[11px] text-ink-subtle hover:bg-panel/80 hover:text-ink cursor-pointer"
      >
        跳过此版
      </button>

      <button
        type="button"
        onclick={() => void appStore.dismissUpdateBanner()}
        title="关闭横幅（本版本不再主动提示，顶栏与托盘仍保留安静徽章）"
        aria-label="关闭更新提示横幅"
        class="rounded-[6px] p-1 text-ink-subtle hover:bg-panel/80 hover:text-ink cursor-pointer"
      >
        <X size={13} />
      </button>
    </div>
  </div>
{/if}
