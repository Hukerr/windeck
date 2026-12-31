<script lang="ts">
  import { version as packageVersion } from '../../package.json';
  import { onDestroy, onMount } from 'svelte';
  import inputLicense from '../../src-tauri/src/mirror/IceScreenTouch.LICENSE?raw';
  import {
    AlertTriangle,
    ArrowUpCircle,
    CheckCircle2,
    ChevronDown,
    ChevronRight,
    Clock,
    Database,
    Download,
    ExternalLink,
    FolderOpen,
    Globe,
    Lock,
    Minimize2,
    Palette,
    RefreshCw,
    RotateCcw,
    Shield,
    ShieldCheck,
    Unlock,
    Upload,
    X,
  } from 'lucide-svelte';
  import ModeToggle from '../components/ModeToggle.svelte';
  import WinDeckLogo from '../components/WinDeckLogo.svelte';
  import FloatBallCard from '../components/panels/FloatBallCard.svelte';
  import HmclPanel from '../components/panels/HmclPanel.svelte';
  import { api, formatApiError } from '../lib/api';
  import { formatBytes, formatCountdown } from '../lib/format';
  import { appStore } from '../lib/stores/app.svelte';
  import QuietUpdates from '../components/QuietUpdates.svelte';
  import { readyAction } from '../lib/update-action';
  import { checkIntervals, intervalLabel } from '../lib/update-interval';
  import type {
    AppSettings,
    ElevationMode,
    GlassTint,
    ReleaseAssetInfo,
    UpdateDownloadStatus,
    WindowBackdrop,
  } from '../lib/types';

  let isSimple = $derived(appStore.settings.uiMode === 'simple');
  const en = $derived(appStore.settings.language === 'en-US');
  const decorationOptions = [
    { id: 'auto', zh: '四季与节日', en: 'Seasons & holidays' },
    { id: 'seasons', zh: '仅四季', en: 'Seasons only' },
    { id: 'off', zh: '关闭', en: 'Off' },
  ] as const;
  let backupBusy = $state(false);
  let fileInputEl = $state<HTMLInputElement | null>(null);

  const REPO_URL = 'https://github.com/Hukerr/windeck';
  const RELEASES_URL = 'https://github.com/Hukerr/windeck/releases';
  let updateChecking = $state(false);
  let updateError = $state<string | null>(null);
  let showReleaseNotes = $state(false);
  let dlStatus = $state<UpdateDownloadStatus | null>(null);
  let folderBusy = $state(false);
  let applyBusy = $derived(appStore.updateApplyBusy || folderBusy);
  let justUpdated = $state(false);
  let autoApplySecs = $state<number | null>(null);
  let dlPollTimer: ReturnType<typeof setInterval> | null = null;
  let autoApplyTimer: ReturnType<typeof setInterval> | null = null;
  let lastNotifiedPhase = '';

  let currentVersion = $derived(
    appStore.lastUpdateCheck?.currentVersion ?? appStore.overview?.appVersion ?? packageVersion,
  );
  let installMode = $derived(
    appStore.lastUpdateCheck?.installMode ?? appStore.overview?.appInstallMode ?? 'portable',
  );
  let updateResult = $derived(appStore.lastUpdateCheck);
  let checksumAsset = $derived(
    updateResult?.assets.find((a) => a.kind === 'checksum') ?? null,
  );
  let recommendedAsset = $derived.by(() => {
    if (!updateResult) return null;
    if (updateResult.recommendedAssetName) {
      const exact = updateResult.assets.find((a) => a.name === updateResult.recommendedAssetName);
      if (exact) return exact;
    }
    return (
      updateResult.assets.find((a) => a.kind === 'portable' || a.kind === 'installer') ?? null
    );
  });
  let alternateExeAsset = $derived.by(() => {
    if (!updateResult || !recommendedAsset) return null;
    return (
      updateResult.assets.find(
        (a) =>
          a.name !== recommendedAsset.name && (a.kind === 'portable' || a.kind === 'installer'),
      ) ?? null
    );
  });
  let isDownloading = $derived(
    !!dlStatus && ['fetching_checksum', 'downloading', 'verifying'].includes(dlStatus.phase),
  );
  let isStagedReady = $derived(
    !!appStore.updateStatus?.isStagedReady &&
      !!updateResult &&
      appStore.updateStatus.latest?.latestTag === updateResult.latestTag,
  );
  let activeDownload = $derived(isStagedReady ? appStore.updateStatus?.download : dlStatus);
  let action = $derived(readyAction(activeDownload));
  let direct = $derived((activeDownload ?? appStore.updateStatus?.download)?.access === 'direct');
  // A portable user may explicitly download the installer instead of updating in place.
  let manualSetup = $derived(
    installMode !== 'nsis' && activeDownload?.applyMode === 'nsis',
  );
  let applyLabel = $derived(manualSetup ? '打开安装程序' : '立即更新并重启');
  const checkSeconds = $derived(appStore.settings.updateCheckIntervalSeconds);
  const intervals = $derived(checkIntervals(checkSeconds));
  const oldClock = $derived(appStore.quiet?.managed && !appStore.quiet.supportsSeconds);
  let savingInterval = $state(false);

  async function setIntervalChoice(seconds: number) {
    if (savingInterval || (seconds !== 0 && !intervals.includes(seconds))) return;
    savingInterval = true;
    try {
      await appStore.saveCheckInterval(seconds);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      savingInterval = false;
    }
  }

  let updatePolicyBadge = $derived.by(() => {
    if (!appStore.settings.autoCheckUpdates) return en ? 'Manual only' : '仅手动检查';
    const download = appStore.settings.backgroundDownloadOptIn;
    const period = intervalLabel(checkSeconds, en);
    if (en) return `Every ${period} · ${download ? 'Pre-download' : 'Notify only'}`;
    return `每 ${period} · ${download ? '后台预下载' : '仅提醒'}`;
  });
  let snoozedUntilLabel = $derived.by(() => {
    const ts = appStore.updateStatus?.snoozedUntilTs ?? 0;
    if (ts <= Math.floor(Date.now() / 1000)) return null;
    const d = new Date(ts * 1000);
    const mm = String(d.getMonth() + 1).padStart(2, '0');
    const dd = String(d.getDate()).padStart(2, '0');
    const hh = String(d.getHours()).padStart(2, '0');
    const mi = String(d.getMinutes()).padStart(2, '0');
    return `${mm}-${dd} ${hh}:${mi}`;
  });
  let dlPercent = $derived.by(() => {
    if (!dlStatus || dlStatus.totalBytes <= 0) return 0;
    return Math.min(100, Math.round((dlStatus.downloadedBytes / dlStatus.totalBytes) * 100));
  });

  function stopDlPolling() {
    if (dlPollTimer !== null) {
      clearInterval(dlPollTimer);
      dlPollTimer = null;
    }
  }

  function cancelAutoApplyCountdown() {
    if (autoApplyTimer !== null) {
      clearInterval(autoApplyTimer);
      autoApplyTimer = null;
    }
    autoApplySecs = null;
    appStore.updateAutoApply = false;
  }

  $effect(() => {
    if (appStore.quiet?.managed) {
      stopDlPolling();
      cancelAutoApplyCountdown();
    }
  });

  function scheduleAutoApply() {
    if (appStore.quiet?.managed || autoApplyTimer !== null || applyBusy || readyAction(dlStatus) !== 'install') return;
    const asset = dlStatus?.assetName;
    autoApplySecs = 2;
    autoApplyTimer = setInterval(() => {
      if (autoApplySecs === null || action !== 'install' || asset !== activeDownload?.assetName) {
        cancelAutoApplyCountdown();
        return;
      }
      if (autoApplySecs <= 1) {
        cancelAutoApplyCountdown();
        void applyUpdateNow();
      } else {
        autoApplySecs -= 1;
      }
    }, 1000);
  }

  function phaseLabel(phase: string): string {
    if (phase === 'fetching_checksum') return '正在获取 SHA-256 校验文件…';
    if (phase === 'downloading') {
      return appStore.updateAutoApply
        ? '正在下载更新包（完成后自动校验并重启）…'
        : '正在应用内下载更新包…';
    }
    if (phase === 'verifying') return '正在校验文件完整性与 SHA-256…';
    if (phase === 'ready') return '下载完成且校验通过';
    if (phase === 'cancelled') return '已取消下载';
    if (phase === 'failed') return '下载失败';
    return '';
  }

  async function pollDownloadOnce() {
    if (!appStore.inTauri) return;
    try {
      const st = await api.getUpdateDownloadStatus();
      dlStatus = st.phase === 'idle' ? null : st;
      if (!['fetching_checksum', 'downloading', 'verifying'].includes(st.phase)) {
        stopDlPolling();
        void appStore.refreshUpdateOverview();
        if (st.phase !== lastNotifiedPhase) {
          lastNotifiedPhase = st.phase;
          if (st.phase === 'ready') {
            if (appStore.updateAutoApply && readyAction(st) === 'install') {
              appStore.pushToast(
                'ok',
                st.sha256Verified
                  ? 'SHA-256 校验通过，2 秒后自动替换并重启 WinDeck…'
                  : '下载完成，2 秒后自动替换并重启 WinDeck…',
              );
              scheduleAutoApply();
            } else {
              appStore.updateAutoApply = false;
              appStore.pushToast(
                'ok',
                st.sha256Verified ? '更新包已下载并通过 SHA-256 校验' : '更新包已下载',
              );
            }
          } else if (st.phase === 'failed' && st.error) {
            appStore.updateAutoApply = false;
            appStore.pushToast('warn', `更新下载失败：${st.error}`);
          }
        }
      }
    } catch {
      stopDlPolling();
    }
  }

  function startDlPolling() {
    stopDlPolling();
    dlPollTimer = setInterval(() => {
      void pollDownloadOnce();
    }, 220);
  }

  async function beginInAppDownload(asset: ReleaseAssetInfo, autoApply = true) {
    if (!appStore.inTauri || !updateResult || isDownloading || applyBusy) return;
    cancelAutoApplyCountdown();
    appStore.updateAutoApply = autoApply && direct && !(asset.kind === 'installer' && installMode !== 'nsis');
    lastNotifiedPhase = '';
    try {
      const st = await api.startUpdateDownload({
        tag: updateResult.latestTag,
        assetName: asset.name,
        downloadUrl: asset.downloadUrl,
        checksumUrl: checksumAsset?.downloadUrl ?? null,
        expectedSize: asset.sizeBytes,
      });
      dlStatus = st;
      startDlPolling();
    } catch (err) {
      appStore.updateAutoApply = false;
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  async function cancelInAppDownload() {
    if (!appStore.inTauri) return;
    cancelAutoApplyCountdown();
    try {
      lastNotifiedPhase = 'cancelled';
      dlStatus = await api.cancelUpdateDownload();
      stopDlPolling();
      appStore.pushToast('info', '已取消更新包下载');
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    }
  }

  async function applyUpdateNow() {
    if (!appStore.inTauri || applyBusy || (action !== 'install' && action !== 'switch')) return;
    cancelAutoApplyCountdown();
    await appStore.applyReadyUpdateNow(action === 'switch');
  }

  async function revealDownloadedFile(quit: boolean) {
    if (!appStore.inTauri || applyBusy || !activeDownload?.savedPath) return;
    cancelAutoApplyCountdown();
    folderBusy = true;
    try {
      // Rust resolves the current package and rechecks its digest before revealing it.
      await api.revealDownloadedUpdate();
      if (quit) await appStore.quitApp();
    } catch (err) {
      await appStore.refreshUpdateOverview();
      appStore.pushToast('error', formatApiError(err));
    } finally {
      folderBusy = false;
    }
  }

  $effect(() => {
    const bgDl = appStore.updateStatus?.download;
    if (!bgDl) return;
    if (bgDl.phase === 'idle') {
      if (dlStatus?.phase === 'ready') {
        cancelAutoApplyCountdown();
        dlStatus = null;
      }
      return;
    }
    if (['fetching_checksum', 'downloading', 'verifying'].includes(bgDl.phase)) {
      dlStatus = bgDl;
      if (dlPollTimer === null) {
        startDlPolling();
      }
    } else if (bgDl.phase === 'failed' && dlStatus?.phase === 'ready') {
      cancelAutoApplyCountdown();
      dlStatus = bgDl;
    } else if (bgDl.phase === 'ready' && (
      dlStatus?.phase !== 'ready' || dlStatus.assetName !== bgDl.assetName || dlStatus.access !== bgDl.access
    )) {
      dlStatus = bgDl;
      // The active poller owns the countdown for a user-initiated update.
      if (!appStore.updateAutoApply) lastNotifiedPhase = 'ready';
    }
  });

  let updateCard = $state<HTMLDivElement>();
  $effect(() => {
    if (appStore.activeTab === 'update') {
      appStore.consumeTabFor('settings');
      (updateCard ?? document.querySelector('[data-wd-release]'))?.scrollIntoView({ block: 'center' });
    }
  });

  onMount(() => {
    if (appStore.activeTab === 'updated') {
      appStore.consumeTabFor('settings');
      justUpdated = true;
      appStore.pushToast('ok', `已完成更新并重启，当前版本 v${currentVersion}`);
    }
    if (!appStore.inTauri) return;
    if (appStore.quiet?.managed) return;
    void appStore.refreshUpdateOverview();
    void api
      .getUpdateDownloadStatus()
      .then((st) => {
        if (st.phase !== 'idle') {
          dlStatus = st;
          lastNotifiedPhase = st.phase;
          if (['fetching_checksum', 'downloading', 'verifying'].includes(st.phase)) {
            startDlPolling();
          } else if (readyAction(st) === 'install' && appStore.updateAutoApply) {
            scheduleAutoApply();
          }
        }
      })
      .catch(() => {});
  });

  onDestroy(() => {
    stopDlPolling();
    // Do not re-arm an old countdown the next time Settings opens.
    cancelAutoApplyCountdown();
  });

  async function checkForUpdate() {
    if (!appStore.inTauri || updateChecking) return;
    updateChecking = true;
    updateError = null;
    try {
      const res = await api.checkAppUpdate();
      appStore.lastUpdateCheck = res;
      void appStore.refreshUpdateOverview();
      if (res.hasUpdate) {
        showReleaseNotes = true;
        appStore.pushToast('info', `发现新版本 ${res.latestTag}，可直接应用内下载更新`);
      } else if (res.isAhead) {
        appStore.pushToast('ok', `当前 v${res.currentVersion} 较线上最新 ${res.latestTag} 更新`);
      } else {
        appStore.pushToast('ok', `当前已是最新版本 (v${res.currentVersion})`);
      }
    } catch (err) {
      const msg = formatApiError(err);
      updateError = msg;
      appStore.pushToast('warn', `检查更新失败：${msg}`);
    } finally {
      updateChecking = false;
    }
  }

  async function openExternalRelease(url: string) {
    if (!appStore.inTauri) return;
    try {
      await api.openReleaseUrl(url);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    }
  }

  async function exportConfig() {
    if (!appStore.inTauri) return;
    backupBusy = true;
    try {
      const json = await api.exportConfigBundle();
      const blob = new Blob([json], { type: 'application/json' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = `windeck-backup-${new Date().toISOString().slice(0, 10)}.json`;
      a.click();
      URL.revokeObjectURL(url);
      appStore.pushToast('ok', '已导出全量配置备份（不含任何密码或敏感凭据）');
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      backupBusy = false;
    }
  }

  async function onImportFile(e: Event) {
    const input = e.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    backupBusy = true;
    try {
      const text = await file.text();
      const res = await api.executeAction('settings.config.import', { bundleJson: text });
      await appStore.init();
      appStore.pushToast('ok', `${res.message}（可在审计页一键回滚）`);
    } catch (err) {
      appStore.pushToast('error', `导入失败：${formatApiError(err)}`);
    } finally {
      backupBusy = false;
      input.value = '';
    }
  }

  const ttlChoices = [
    { secs: 60, label: '1 分钟' },
    { secs: 180, label: '3 分钟' },
    { secs: 300, label: '5 分钟（推荐）' },
    { secs: 600, label: '10 分钟' },
    { secs: 1800, label: '30 分钟' },
  ];

  function patch(partial: Partial<AppSettings>) {
    void appStore.saveSettings({ ...appStore.settings, ...partial });
  }

  function setElevMode(mode: ElevationMode) {
    patch({ elevationMode: mode });
  }
</script>

{#snippet readyButtons()}
  {#if action === 'install' || action === 'switch'}
    <button
      type="button"
      onclick={() => void applyUpdateNow()}
      disabled={applyBusy}
      class="inline-flex items-center gap-1.5 rounded-lg bg-ok px-3.5 py-1.5 text-[12px] font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
    >
      <RotateCcw size={13.5} class={applyBusy ? 'animate-spin' : ''} />
      <span>{applyBusy ? '正在处理…' : action === 'switch' ? '切换到普通权限' : applyLabel}</span>
    </button>
  {/if}
  {#if autoApplySecs !== null && !applyBusy}
    <button
      type="button"
      onclick={cancelAutoApplyCountdown}
      class="inline-flex items-center gap-1 rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[11.5px] font-medium text-ink hover:border-warn cursor-pointer"
    >
      <X size={12.5} />
      <span>取消自动重启</span>
    </button>
  {/if}
  {#if activeDownload?.savedPath && action !== 'none'}
    {#if action === 'manual'}
      <button
        type="button" disabled={applyBusy}
        onclick={() => void revealDownloadedFile(true)}
        class="inline-flex items-center gap-1.5 rounded-lg bg-accent px-3.5 py-1.5 text-[12px] font-medium text-accent-ink hover:opacity-90 disabled:opacity-50 cursor-pointer"
      >
        <FolderOpen size={13.5} />
        <span>定位更新包并退出 WinDeck</span>
      </button>
    {/if}
    <button
      type="button" disabled={applyBusy}
      onclick={() => void revealDownloadedFile(false)}
      class="inline-flex items-center gap-1.5 rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[11.5px] font-medium text-ink-muted hover:border-accent hover:text-ink disabled:opacity-50 cursor-pointer"
    >
      <FolderOpen size={12.5} />
      <span>{action === 'manual' ? '仅打开文件夹' : '打开文件夹'}</span>
    </button>
  {/if}
{/snippet}

{#snippet intervalSelect(allowOff: boolean)}
  <select
    data-qs-persisted
    class="shrink-0 cursor-pointer rounded-lg bg-surface px-2 py-1 text-[12px] text-ink"
    aria-label={en ? 'Check interval' : '检查间隔'}
    disabled={savingInterval}
    data-qs-busy={savingInterval || undefined}
    value={appStore.settings.autoCheckUpdates ? checkSeconds : 0}
    onchange={(event) => {
      const select = event.currentTarget;
      const seconds = Number(select.value);
      select.value = String(appStore.settings.autoCheckUpdates ? checkSeconds : 0);
      void setIntervalChoice(seconds);
    }}
  >
    {#if allowOff}
      <option value={0}>{intervalLabel(0, en)}</option>
    {/if}
    {#each intervals as seconds (seconds)}
      <option value={seconds} disabled={allowOff && oldClock && seconds % 3600 !== 0}>
        {intervalLabel(seconds, en)}
      </option>
    {/each}
  </select>
{/snippet}

{#snippet updateHelp()}
  {#if action === 'switch' || action === 'manual'}
    <div class="space-y-1.5 text-[12px] leading-relaxed text-ink-muted" role="status">
      {#if action === 'switch'}
        <p>WinDeck 正以管理员身份运行。切换后会用当前账号的普通权限重新打开此页，请再次确认安装，无需重新下载。</p>
      {:else}
        <p class="font-medium text-ink">
          {#if activeDownload?.access === 'policy'}
            系统脚本策略不允许自动更新或无法读取策略。请保留现有安全设置。
          {:else if activeDownload?.access === 'readOnly'}
            {activeDownload.assetKind === 'installer'
              ? '当前安装目录不可写，请联系管理员完成安装。'
              : '当前目录不可写，请把便携版放在你有写入权限的文件夹。'}
          {:else if activeDownload?.access === 'launchFailed'}
            自动更新程序未能启动，已保留更新包。
          {:else}
            无法使用普通权限自动安装。无需反复重启，直接使用已下载的文件即可。
          {/if}
        </p>
      {/if}
      {#if activeDownload?.assetKind === 'installer'}
        <p>手动更新时，先定位安装包并退出 WinDeck，再双击选中的安装包，按向导完成安装。</p>
      {:else}
        <p>手动更新时，先定位文件并退出 WinDeck。将新版复制到原目录，替换旧程序并保留原文件名，再打开。</p>
      {/if}
      <p class="break-all select-text font-mono text-[11.5px] text-ink">{activeDownload?.assetName}</p>
    </div>
  {/if}
{/snippet}

<div class="mx-auto max-w-4xl space-y-4">
  <!-- Mode Header -->
  <section class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-panel px-5 py-4">
    <div class="space-y-0.5">
      <h2 class="text-[16px] font-semibold text-ink">
        {isSimple ? '软件设置' : '软件设置 · 专业模式'}
      </h2>
      <p class="text-[12.5px] text-ink-subtle">
        {isSimple
          ? '调整外观主题、界面难易度、关窗省内存与管理员弹窗频率。'
          : '配置 WebView2 销毁策略、按需提权命名管道超时、外观与本地 SQLite 存储信息。'}
      </p>
    </div>
    <ModeToggle />
  </section>

  {#if appStore.quiet?.available && (appStore.settings.autoCheckUpdates || appStore.quiet.managed)}
    <section class="rounded-xl border border-border bg-panel p-5 space-y-3">
      {#if appStore.quiet.managed}
      <div class="flex flex-wrap items-center gap-2" bind:this={updateCard}>
        <WinDeckLogo size={16} variant="badge" />
        <h3 class="font-semibold text-ink">WinDeck v{appStore.overview?.appVersion ?? currentVersion}</h3>
        <button onclick={() => void openExternalRelease(RELEASES_URL)} class="ml-auto text-[12px] text-accent hover:underline">
          {appStore.settings.language === 'en-US' ? 'Release notes & manual repair' : '更新说明与手动修复'}
        </button>
      </div>
      {/if}
      <QuietUpdates />
      {#if appStore.quiet.managed && appStore.quiet.choice}
        <div class="flex items-center justify-between text-[12px] text-ink-muted">
          <span>{en ? 'Stable release check interval' : '正式版检查间隔'}</span>
          {@render intervalSelect(true)}
        </div>
        {#if oldClock}
          <p class="text-[12px] text-ink-muted" role="status">
            {en ? 'This launcher only supports whole hours. Install a current signed build once to use minute intervals.'
              : '当前启动器仅支持整小时。请用新版签名安装包覆盖安装一次，即可选择分钟。'}
          </p>
        {/if}
      {/if}
    </section>
  {/if}

  {#if !appStore.quiet?.managed}
  <section class="rounded-xl border border-border bg-panel p-5 space-y-3.5">
    <div data-wd-release class="flex flex-wrap items-center justify-between gap-3">
      <div class="space-y-1">
        <div class="flex flex-wrap items-center gap-2">
          <ArrowUpCircle size={16} class="text-accent" />
          <WinDeckLogo size={14} variant="badge" />
          <h3 class="text-[14.5px] font-semibold text-ink">版本与一键更新</h3>
          <span class="rounded-full bg-surface px-2 py-0.5 font-mono text-[11px] font-medium text-ink ring-1 ring-border">
            v{currentVersion}
          </span>
          <span class="rounded-full bg-surface px-2 py-0.5 text-[10.5px] text-ink-muted ring-1 ring-border">
            {installMode === 'nsis' ? '安装版 · NSIS' : '便携版'}
          </span>
          <span class="rounded-full bg-accent-soft px-2 py-0.5 text-[10.5px] font-medium text-accent">
            {updatePolicyBadge}
          </span>
          {#if justUpdated}
            <span class="inline-flex items-center gap-1 rounded-full bg-ok/15 px-2 py-0.5 text-[10.5px] font-medium text-ok">
              <CheckCircle2 size={11} />
              <span>刚刚已完成更新</span>
            </span>
          {/if}
        </div>
        {#if direct}
          <p class="text-[12px] text-ink-subtle">
            {installMode === 'nsis'
              ? '安装版会在原目录更新并自动重启 WinDeck，保留设置和快捷方式。仅下载不会安装。'
              : '便携版更新会核对文件完整性、备份旧程序并重启。仅下载不会安装。'}
          </p>
        {:else}
          <p class="text-[12px] text-ink-muted">应用内安装需要普通权限。下载和校验不会退出 WinDeck。</p>
        {/if}
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <button
          type="button"
          onclick={() => void openExternalRelease(REPO_URL)}
          disabled={!appStore.inTauri}
          class="flex items-center gap-1.5 rounded-lg border border-border bg-surface px-2.5 py-1.5 text-[12px] font-medium text-ink-muted hover:border-border-strong hover:text-ink disabled:opacity-50 cursor-pointer"
        >
          <ExternalLink size={13} />
          <span>GitHub</span>
        </button>
        <button
          type="button"
          onclick={() => void checkForUpdate()}
          disabled={updateChecking || isDownloading || applyBusy || !appStore.inTauri}
          class="flex items-center gap-1.5 rounded-lg bg-accent px-3.5 py-1.5 text-[12px] font-medium text-accent-ink hover:opacity-90 disabled:opacity-50 cursor-pointer"
        >
          <RefreshCw size={13.5} class={updateChecking ? 'animate-spin' : ''} />
          <span>{updateChecking ? '正在检查…' : '检查更新'}</span>
        </button>
      </div>
    </div>

    <!-- Quiet cooldown-gated auto-check + background pre-download policy -->
    <div class="space-y-3 border-t border-border pt-3">
      <div class="flex items-center justify-between gap-4">
        <div>
          <div class="text-[12.5px] font-medium text-ink">低频自动检查更新</div>
          <div class="text-[11.5px] text-ink-subtle">
            {en ? 'The regular updater checks when the window opens or you change the interval, subject to the cooldown.'
              : '普通更新器在打开主窗口或修改间隔时检查。冷却时间内不重复请求。'}
          </div>
        </div>
        <button
          type="button"
          role="switch"
          aria-checked={appStore.settings.autoCheckUpdates}
          aria-label="低频自动检查更新"
          disabled={savingInterval}
          onclick={() => void setIntervalChoice(appStore.settings.autoCheckUpdates ? 0 : checkSeconds)}
          class="relative inline-flex h-5.5 w-10 shrink-0 items-center rounded-full transition-colors cursor-pointer {appStore.settings.autoCheckUpdates
            ? 'bg-accent'
            : 'bg-border-strong'}"
        >
          <span
            class="inline-block h-4 w-4 transform rounded-full bg-white shadow-xs transition-transform {appStore.settings.autoCheckUpdates
              ? 'translate-x-5'
              : 'translate-x-0.5'}"
          ></span>
        </button>
      </div>

      {#if appStore.settings.autoCheckUpdates}
        <div class="space-y-2.5 rounded-lg border border-border/80 bg-surface/65 p-3">
          <div class="flex flex-wrap items-center justify-between gap-3">
            <div>
              <div class="text-[12px] font-medium text-ink">检查冷却周期</div>
              <div class="text-[11px] text-ink-subtle">
                每个周期内最多静默检查一次；每个新版本仅首次展示轻横幅，关闭后保留顶栏与托盘安静徽章。
              </div>
            </div>
            {@render intervalSelect(true)}
          </div>

          <div class="flex items-center justify-between gap-4 border-t border-border/70 pt-2.5">
            <div>
              <div class="text-[12px] font-medium text-ink">后台预下载并校验</div>
              <div class="text-[11px] text-ink-subtle">
                默认只提醒。开启后会在后台下载并校验更新包，安装前仍需你确认。
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={appStore.settings.backgroundDownloadOptIn}
              aria-label="后台预下载并校验"
              onclick={() =>
                patch({ backgroundDownloadOptIn: !appStore.settings.backgroundDownloadOptIn })}
              class="relative inline-flex h-5.5 w-10 shrink-0 items-center rounded-full transition-colors cursor-pointer {appStore.settings.backgroundDownloadOptIn
                ? 'bg-accent'
                : 'bg-border-strong'}"
            >
              <span
                class="inline-block h-4 w-4 transform rounded-full bg-white shadow-xs transition-transform {appStore.settings.backgroundDownloadOptIn
                  ? 'translate-x-5'
                  : 'translate-x-0.5'}"
              ></span>
            </button>
          </div>
        </div>
      {/if}

      {#if appStore.updateStatus?.skippedTag || snoozedUntilLabel}
        <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-panel-alt/70 px-3 py-2 text-[11.5px] text-ink-muted">
          <div class="flex flex-wrap items-center gap-2">
            <Clock size={13} class="shrink-0 text-ink-subtle" />
            {#if appStore.updateStatus?.skippedTag}
              <span>已跳过版本 <span class="font-mono text-ink">{appStore.updateStatus.skippedTag}</span>（新版本发布前不再提示）</span>
            {:else if snoozedUntilLabel}
              <span>更新横幅已暂缓提醒至 <span class="font-mono text-ink">{snoozedUntilLabel}</span>（顶栏与托盘徽章仍保留）</span>
            {/if}
          </div>
          <button
            type="button"
            onclick={() =>
              void (appStore.updateStatus?.skippedTag
                ? appStore.skipUpdateVersion(null)
                : appStore.clearUpdateSnooze())}
            class="rounded-md border border-border bg-panel px-2 py-0.5 text-[11px] font-medium text-ink hover:border-accent hover:text-accent cursor-pointer"
          >
            恢复提醒
          </button>
        </div>
      {/if}
    </div>

    {#if updateError}
      <div class="flex flex-wrap items-center justify-between gap-2.5 rounded-lg border border-warn/40 bg-warn/10 px-3.5 py-2.5 text-[12px]">
        <div class="flex items-center gap-2 text-ink">
          <AlertTriangle size={15} class="shrink-0 text-warn" />
          <span>{updateError}</span>
        </div>
        <button
          type="button"
          onclick={() => void openExternalRelease(RELEASES_URL)}
          class="inline-flex shrink-0 items-center gap-1 rounded-md border border-warn/40 bg-panel px-2.5 py-1 text-[11.5px] font-medium text-ink hover:border-warn cursor-pointer"
        >
          <ExternalLink size={12} />
          <span>浏览器查看发行版</span>
        </button>
      </div>
    {/if}

    {#if updateResult}
      <div
        class="space-y-3 rounded-xl border px-4 py-3.5 {isStagedReady
          ? 'border-ok/45 bg-ok/10'
          : updateResult.hasUpdate
            ? 'border-accent/45 bg-accent-soft/45'
            : 'border-border bg-panel-alt/70'}"
      >
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-2 text-[13px] font-semibold text-ink">
            {#if isStagedReady}
              <ShieldCheck size={16} class="shrink-0 text-ok" />
              <span>
                新版本 <span class="font-mono text-ok">{updateResult.latestTag}</span>
                <span>{action === 'install' ? '已就绪' : '已下载'}</span>
              </span>
              <span class="rounded-full bg-ok px-2 py-0.5 text-[10.5px] font-medium text-white">
                SHA-256 ✓
              </span>
            {:else if updateResult.hasUpdate}
              <ArrowUpCircle size={16} class="shrink-0 text-accent" />
              <span>
                发现新版本 <span class="font-mono text-accent">{updateResult.latestTag}</span>
              </span>
              <span class="rounded-full bg-accent px-2 py-0.5 text-[10.5px] font-medium text-accent-ink">
                {direct ? '可一键更新' : '可下载更新'}
              </span>
            {:else if updateResult.isAhead}
              <CheckCircle2 size={16} class="shrink-0 text-accent" />
              <span>
                当前为较新的本地版本（<span class="font-mono">v{updateResult.currentVersion}</span>，线上最新 <span class="font-mono">{updateResult.latestTag}</span>）
              </span>
            {:else}
              <CheckCircle2 size={16} class="shrink-0 text-ok" />
              <span>
                当前已是最新版本（<span class="font-mono">{updateResult.latestTag}</span>）
              </span>
            {/if}
          </div>
          <div class="flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-ink-subtle tabular-nums">
            {#if updateResult.publishedAt}
              <span>发布于 {updateResult.publishedAt}</span>
            {/if}
            <span>检查于 {updateResult.checkedAt}</span>
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-2">
          {#if updateResult.hasUpdate && isStagedReady}
            {@render readyButtons()}
          {:else if updateResult.hasUpdate && recommendedAsset}
            <button
              type="button"
              onclick={() => void beginInAppDownload(recommendedAsset, true)}
              disabled={isDownloading || applyBusy}
              class="inline-flex items-center gap-1.5 rounded-lg bg-accent px-3.5 py-1.5 text-[12px] font-medium text-accent-ink hover:opacity-90 disabled:opacity-50 cursor-pointer"
            >
              <Download size={13.5} />
              <span>
                <span>{!direct ? '下载并校验' : recommendedAsset.kind === 'installer' && installMode !== 'nsis'
                  ? '下载安装包'
                  : '一键更新并重启'}</span> ({formatBytes(recommendedAsset.sizeBytes)})
              </span>
            </button>
            {#if direct}
              <button
                type="button"
                onclick={() => void beginInAppDownload(recommendedAsset, false)}
                disabled={isDownloading || applyBusy}
                class="inline-flex items-center gap-1.5 rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[11.5px] font-medium text-ink hover:border-accent hover:text-accent disabled:opacity-50 cursor-pointer"
              >
                <span>仅下载不重启</span>
              </button>
            {/if}
          {:else if recommendedAsset && !updateResult.isAhead}
            <button
              type="button"
              onclick={() => void beginInAppDownload(recommendedAsset, true)}
              disabled={isDownloading || applyBusy}
              title={direct ? '重新下载当前版本，通过校验后更新并重启 WinDeck' : '下载并校验'}
              class="inline-flex items-center gap-1.5 rounded-lg border border-border bg-panel px-3 py-1.5 text-[11.5px] font-medium text-ink hover:border-accent hover:text-accent disabled:opacity-50 cursor-pointer"
            >
              <RotateCcw size={12.5} />
              <span>{direct ? '重新下载当前版并重启' : '下载并校验'} ({formatBytes(recommendedAsset.sizeBytes)})</span>
            </button>
          {/if}
          {#if updateResult.hasUpdate && alternateExeAsset}
            <button
              type="button"
              onclick={() => void beginInAppDownload(alternateExeAsset, false)}
              disabled={isDownloading || applyBusy}
              class="inline-flex items-center gap-1.5 rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[11.5px] font-medium text-ink-muted hover:border-accent hover:text-accent disabled:opacity-50 cursor-pointer"
            >
              <span>
                {alternateExeAsset.kind === 'installer'
                  ? `改下安装包 (${formatBytes(alternateExeAsset.sizeBytes)})`
                  : `改下便携版 (${formatBytes(alternateExeAsset.sizeBytes)})`}
              </span>
            </button>
          {/if}
          <button
            type="button"
            onclick={() => void openExternalRelease(updateResult.releaseUrl)}
            class="inline-flex items-center gap-1.5 rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[11.5px] font-medium text-ink-muted hover:border-border-strong hover:text-ink cursor-pointer"
          >
            <ExternalLink size={12.5} />
            <span>发行版页面</span>
          </button>
          {#if updateResult.hasUpdate && appStore.updateStatus?.skippedTag !== updateResult.latestTag}
            <button
              type="button"
              onclick={() => void appStore.skipUpdateVersion(updateResult.latestTag)}
              class="inline-flex items-center gap-1 rounded-lg px-2 py-1.5 text-[11.5px] font-medium text-ink-subtle hover:bg-surface hover:text-ink cursor-pointer"
            >
              <span>跳过此版本</span>
            </button>
          {/if}
          {#if updateResult.releaseNotes}
            <button
              type="button"
              onclick={() => (showReleaseNotes = !showReleaseNotes)}
              class="inline-flex items-center gap-1 rounded-lg px-2 py-1.5 text-[11.5px] font-medium text-ink-subtle hover:bg-surface hover:text-ink cursor-pointer"
            >
              {#if showReleaseNotes}
                <ChevronDown size={13} />
                <span>收起更新说明</span>
              {:else}
                <ChevronRight size={13} />
                <span>查看更新说明</span>
              {/if}
            </button>
          {/if}
        </div>

        {#if isStagedReady && action !== 'install'}
          {@render updateHelp()}
        {:else if direct && !updateResult.isAhead}
          <p class="text-[11.5px] text-ink-subtle">
            {#if isStagedReady}
              {manualSetup
                ? '这是安装包。打开后可在简体中文向导中选择安装位置。'
                : activeDownload?.applyMode === 'nsis'
                  ? '安装包已通过校验。点击「立即更新并重启」后，WinDeck 会退出，在原目录更新并自动重新打开。'
                  : '新版便携程序已通过校验。更新时会先备份旧程序，再替换并重启 WinDeck。'}
            {:else if updateResult.hasUpdate}
              {recommendedAsset?.kind === 'installer' && installMode !== 'nsis'
                ? '这是安装包。打开后可在简体中文向导中选择安装位置。'
                : '选择「一键更新并重启」后，校验通过时会开始 2 秒倒计时，期间可取消。仅下载不会启动安装。'}
            {:else}
              可点击「重新下载当前版并重启」直接实测完整自更新流程，也可用于修复当前可执行文件。
            {/if}
          </p>
        {/if}

        {#if showReleaseNotes && updateResult.releaseNotes}
          <pre class="max-h-56 overflow-y-auto whitespace-pre-wrap break-words rounded-lg border border-border bg-surface/85 px-3.5 py-2.5 font-sans text-[12px] leading-relaxed text-ink-muted select-text">{updateResult.releaseNotes}</pre>
        {/if}

        {#if !isSimple}
          <div class="space-y-1.5 border-t border-border/80 pt-2.5 text-[11px] text-ink-subtle">
            <div class="flex flex-wrap items-center gap-x-4 gap-y-1 font-mono">
              <span>API: {updateResult.sourceUrl}</span>
              <span>Tag: {updateResult.latestTag}</span>
              <span>Mode: {updateResult.installMode}</span>
            </div>
            {#if updateResult.assets.length > 0}
              <div class="flex flex-wrap gap-1.5 pt-0.5">
                {#each updateResult.assets as asset (asset.name)}
                  {#if asset.kind === 'installer' || asset.kind === 'portable'}
                    <button
                      type="button"
                      disabled={isDownloading || applyBusy}
                      onclick={() => void beginInAppDownload(asset, false)}
                      title={`应用内直接下载并校验 ${asset.name}（不自动重启）`}
                      class="inline-flex items-center gap-1 rounded border border-border bg-surface px-2 py-0.5 font-mono text-[10.5px] text-ink-muted hover:border-accent hover:text-accent disabled:opacity-50 cursor-pointer"
                    >
                      <Download size={10.5} />
                      <span>{asset.name}</span>
                      <span class="opacity-70">({formatBytes(asset.sizeBytes)})</span>
                    </button>
                  {:else}
                    <button
                      type="button"
                      onclick={() => void openExternalRelease(asset.downloadUrl)}
                      title={asset.downloadUrl}
                      class="inline-flex items-center gap-1 rounded border border-border bg-surface px-2 py-0.5 font-mono text-[10.5px] text-ink-muted hover:border-border-strong hover:text-ink cursor-pointer"
                    >
                      <ExternalLink size={10} />
                      <span>{asset.name}</span>
                      <span class="opacity-70">({formatBytes(asset.sizeBytes)})</span>
                    </button>
                  {/if}
                {/each}
              </div>
            {/if}
          </div>
        {/if}
      </div>
    {/if}

    {#if action !== 'none' && activeDownload?.savedPath && (!isSimple || action === 'manual')}
      <details class="text-[11.5px] text-ink-muted">
        <summary class="w-fit cursor-pointer hover:text-ink">更新包位置与校验值</summary>
        <div class="space-y-1 pt-1 font-mono select-text break-all">
          <div>{activeDownload.savedPath}</div>
          {#if activeDownload.sha256Actual}
            <div>SHA-256: {activeDownload.sha256Actual}</div>
          {/if}
        </div>
      </details>
    {/if}

    {#if dlStatus && dlStatus.phase !== 'idle' && !(isStagedReady && dlStatus.phase === 'ready' && autoApplySecs === null)}
      <div
        class="space-y-2.5 rounded-xl border px-4 py-3 text-[12px] {dlStatus.phase === 'ready'
          ? 'border-ok/45 bg-ok/10'
          : dlStatus.phase === 'failed'
            ? 'border-warn/45 bg-warn/10'
            : 'border-border bg-surface/80'}"
      >
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-2 font-medium text-ink">
            {#if dlStatus.phase === 'ready'}
              <ShieldCheck size={15.5} class="shrink-0 text-ok" />
              <span>
                {#if autoApplySecs !== null}
                  {dlStatus.sha256Verified ? 'SHA-256 校验通过 · ' : ''}将在 <span class="font-mono text-ok">{autoApplySecs}</span> 秒后自动替换并重启…
                {:else}
                  {dlStatus.assetName ?? '更新包'} · {dlStatus.sha256Verified
                    ? '已下载并通过 SHA-256 校验'
                    : '下载完成'}
                {/if}
              </span>
            {:else if dlStatus.phase === 'failed'}
              <AlertTriangle size={15} class="shrink-0 text-warn" />
              <span>{dlStatus.error ?? '下载失败'}</span>
            {:else if dlStatus.phase === 'cancelled'}
              <span class="text-ink-muted">{dlStatus.assetName ?? '更新包'} · 已取消下载</span>
            {:else}
              <RefreshCw size={14} class="shrink-0 animate-spin text-accent" />
              <span>{phaseLabel(dlStatus.phase)}</span>
              {#if dlStatus.assetName}
                <span class="hidden font-mono text-[11px] text-ink-subtle sm:inline">
                  {dlStatus.assetName}
                </span>
              {/if}
            {/if}
          </div>

          <div class="flex items-center gap-2">
            {#if isDownloading}
              <span class="font-mono text-[11px] text-ink-muted tabular-nums">
                {formatBytes(dlStatus.downloadedBytes)}
                {#if dlStatus.totalBytes > 0}
                  / {formatBytes(dlStatus.totalBytes)} ({dlPercent}%)
                {/if}
                {#if dlStatus.speedBytesPerSec > 0}
                  · {formatBytes(dlStatus.speedBytesPerSec)}/s
                {/if}
              </span>
              <button
                type="button"
                onclick={() => void cancelInAppDownload()}
                class="inline-flex items-center gap-1 rounded-md border border-border bg-panel px-2 py-0.5 text-[11px] text-ink-muted hover:border-danger/50 hover:text-danger cursor-pointer"
              >
                <X size={11.5} />
                <span>取消</span>
              </button>
            {:else if dlStatus.phase === 'failed' || dlStatus.phase === 'cancelled'}
              <button
                type="button"
                onclick={() => (dlStatus = null)}
                aria-label="关闭提示"
                class="rounded p-0.5 text-ink-subtle hover:bg-panel hover:text-ink cursor-pointer"
              >
                <X size={13} />
              </button>
            {/if}
          </div>
        </div>

        {#if isDownloading}
          <div class="h-2 w-full overflow-hidden rounded-full bg-border">
            <div
              class="h-full rounded-full bg-accent transition-[width] duration-150 ease-out"
              style="width: {dlStatus.phase === 'fetching_checksum'
                ? 8
                : dlStatus.phase === 'verifying'
                  ? 100
                  : Math.max(4, dlPercent)}%"
            ></div>
          </div>
        {/if}

        {#if dlStatus.phase === 'ready' && action !== 'none' && !isStagedReady}
          <div class="flex flex-wrap items-center gap-2 pt-0.5">
            {@render readyButtons()}
          </div>
          {@render updateHelp()}
        {/if}
      </div>
    {/if}
  </section>

  {/if}
  <!-- Language Switcher (Default zh-CN / Instant English) -->
  <section class="rounded-xl border border-border bg-panel p-5 space-y-3.5">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div class="flex items-center gap-2">
        <Globe size={16} class="text-accent" />
        <h3 class="text-[14.5px] font-semibold text-ink">界面语言 / Language</h3>
      </div>
      <span
        data-no-i18n
        class="rounded-full bg-surface px-2.5 py-0.5 font-mono text-[11px] text-ink-muted ring-1 ring-border"
      >
        {appStore.settings.language === 'en-US' ? 'English (en-US)' : '简体中文 (zh-CN)'}
      </span>
    </div>
    <div class="grid grid-cols-1 gap-2.5 border-t border-border pt-3.5 sm:grid-cols-2">
      <button
        type="button"
        onclick={() => void appStore.setLanguage('zh-CN')}
        class="rounded-xl border p-3.5 text-left transition-colors cursor-pointer {appStore.settings.language !== 'en-US'
          ? 'border-accent bg-accent-soft ring-1 ring-accent/25'
          : 'border-border bg-panel-alt hover:border-border-strong'}"
      >
        <div class="flex items-center justify-between gap-2">
          <span data-no-i18n class="text-[13.5px] font-semibold text-ink">简体中文</span>
          <span class="rounded-full bg-surface px-2 py-0.5 text-[10px] font-medium text-ink-muted ring-1 ring-border">
            默认
          </span>
        </div>
        <p class="mt-1 text-[12px] text-ink-subtle leading-relaxed">
          全站界面与系统托盘默认使用简体中文显示
        </p>
      </button>
      <button
        type="button"
        onclick={() => void appStore.setLanguage('en-US')}
        class="rounded-xl border p-3.5 text-left transition-colors cursor-pointer {appStore.settings.language === 'en-US'
          ? 'border-accent bg-accent-soft ring-1 ring-accent/25'
          : 'border-border bg-panel-alt hover:border-border-strong'}"
      >
        <div class="flex items-center justify-between gap-2">
          <span data-no-i18n class="text-[13.5px] font-semibold text-ink">English</span>
          <span class="rounded-full bg-accent-soft px-2 py-0.5 text-[10px] font-medium text-accent">
            即时切换
          </span>
        </div>
        <p data-no-i18n class="mt-1 text-[12px] text-ink-subtle leading-relaxed">
          Switch UI and system tray to English immediately (saved locally, no restart needed)
        </p>
      </button>
    </div>
  </section>

  <!-- Appearance & UI Mode -->
  <section class="rounded-xl border border-border bg-panel p-5 space-y-4">
    <div class="flex items-center gap-2">
      <Palette size={16} class="text-accent" />
      <h3 class="text-[14.5px] font-semibold text-ink">界面模式与外观主题</h3>
    </div>
    <div class="grid grid-cols-1 gap-2.5 border-t border-border pt-4 sm:grid-cols-2">
      <button
        type="button"
        onclick={() => patch({ uiMode: 'simple' })}
        class="rounded-xl border p-3.5 text-left transition-colors cursor-pointer {appStore.settings.uiMode === 'simple'
          ? 'border-accent bg-accent-soft ring-1 ring-accent/25'
          : 'border-border bg-panel-alt hover:border-border-strong'}"
      >
        <div class="text-[13.5px] font-semibold text-ink">简单模式（推荐）</div>
        <p class="mt-1 text-[12px] text-ink-subtle leading-relaxed">
          所有页面都用大白话解释每个选项，自动隐藏 GUID、注册表路径、命令行和底层硬件参数，带防误操作二次确认。
        </p>
      </button>
      <button
        type="button"
        onclick={() => patch({ uiMode: 'expert' })}
        class="rounded-xl border p-3.5 text-left transition-colors cursor-pointer {appStore.settings.uiMode === 'expert'
          ? 'border-accent bg-accent-soft ring-1 ring-accent/25'
          : 'border-border bg-panel-alt hover:border-border-strong'}"
      >
        <div class="text-[13.5px] font-semibold text-ink">专业模式</div>
        <p class="mt-1 text-[12px] text-ink-subtle leading-relaxed">
          展示全部底层来源、原始键名、GUID、命令行参数、系统级任务与服务、JSON 快照对比和原始诊断日志。
        </p>
      </button>
    </div>
    <div class="grid grid-cols-1 gap-2.5 border-t border-border pt-4 sm:grid-cols-3">
      {#each [
        { id: 'system', label: '跟随系统', desc: '自动匹配 Win11 深浅液态玻璃', swatches: ['#dce6f2', '#3898ff', '#121622'] },
        { id: 'light', label: '浅色液态玻璃', desc: '通透霜白 · 悬浮毛玻璃', swatches: ['#e5ebf3', '#ffffff', '#0071e3'] },
        { id: 'dark', label: '暗色液态玻璃', desc: '深邃护眼 · 可选三色底光', swatches: ['#0d121d', '#1d2230', '#3898ff'] },
      ] as t}
        <button
          type="button"
          onclick={() => patch({ theme: t.id as AppSettings['theme'] })}
          class="rounded-xl border px-3 py-2.5 text-left transition-colors cursor-pointer {appStore.settings.theme === t.id
            ? 'border-accent bg-accent-soft text-ink ring-1 ring-accent/30'
            : 'border-border bg-panel-alt text-ink-muted hover:border-border-strong hover:text-ink'}"
        >
          <div class="flex items-center justify-between gap-2">
            <span class="text-[12.5px] font-semibold text-ink">{t.label}</span>
            <span class="flex items-center overflow-hidden rounded-[3px] ring-1 ring-black/20" aria-hidden="true">
              {#each t.swatches as hex}
                <span class="h-2.5 w-2.5" style="background-color: {hex}"></span>
              {/each}
            </span>
          </div>
          <div class="mt-0.5 text-[11px] text-ink-subtle">{t.desc}</div>
        </button>
      {/each}
    </div>

    <div class="flex flex-wrap items-center justify-between gap-3 border-t border-border pt-4" data-no-i18n>
      <div class="min-w-48 flex-1 space-y-1">
        <div class="flex items-center gap-2 text-[13px] font-semibold text-ink">
          {en ? 'Seasonal decorations' : '季节装扮'}
          {#if appStore.decoration}
            <span class="inline-flex items-center gap-1.5 text-xs font-medium text-ink-muted">
              <span class="size-2.5 rounded-full border border-border" style:background={appStore.decoration.light}></span>
              {en ? appStore.decoration.en : appStore.decoration.zh}
            </span>
          {/if}
        </div>
        <p class="text-[12px] text-ink-subtle">
          {en ? 'Follows the PC date across the app, widgets and floating windows.' : '按本机日期自动切换，同步到各页面、组件和悬浮窗。'}
        </p>
      </div>
      <div role="group" aria-label={en ? 'Seasonal decorations' : '季节装扮'} class="wd-seg flex flex-wrap gap-0.5 rounded-xl p-1">
        {#each decorationOptions as option}
          {@const active = appStore.settings.decorationMode === option.id}
          <button type="button" aria-pressed={active}
            class="cursor-pointer rounded-lg px-3 py-1.5 text-[12px] {active ? 'wd-seg-active text-ink font-semibold' : 'text-ink-muted hover:text-ink'}"
            onclick={() => !active && patch({ decorationMode: option.id })}>
            {en ? option.en : option.zh}
          </button>
        {/each}
      </div>
    </div>

    <div class="grid grid-cols-1 gap-4 border-t border-border pt-4 lg:grid-cols-2">
      <!-- Dark Liquid Glass Ambient Tint (all 3 preserved) -->
        <div class="space-y-2">
          <div class="flex items-center justify-between gap-2">
            <span class="text-[12.5px] font-medium text-ink">暗色液态玻璃底光</span>
            <span class="text-[11px] text-ink-subtle">深色模式下顶栏圆点也可快切</span>
          </div>
          <div class="grid grid-cols-3 gap-2">
            {#each [
              { id: 'dusk', label: '深空暮蓝', note: '冷峻蓝灰', bg: 'linear-gradient(135deg, #3e78c8 0%, #1b2c48 100%)' },
              { id: 'titanium', label: '烟熏钛金', note: '纯中性零偏色', bg: 'linear-gradient(135deg, #8d94a3 0%, #2d3038 100%)' },
              { id: 'warm', label: '暖夜曜石', note: '暖珀护眼', bg: 'linear-gradient(135deg, #e08b63 0%, #422b22 100%)' },
            ] as g}
              {@const active = appStore.settings.glassTint === g.id}
              <button
                type="button"
                onclick={() => patch({ glassTint: g.id as GlassTint })}
                class="flex items-center gap-2 rounded-xl border px-2.5 py-2 text-left transition-colors cursor-pointer {active
                  ? 'border-accent bg-accent-soft ring-1 ring-accent/25'
                  : 'border-border bg-panel-alt hover:border-border-strong'}"
              >
                <span
                  class="h-4 w-4 shrink-0 rounded-full ring-1 ring-white/30"
                  style="background: {g.bg};"
                  aria-hidden="true"
                ></span>
                <div class="min-w-0">
                  <div class="truncate text-[12px] font-semibold text-ink">{g.label}</div>
                  <div class="truncate text-[10.5px] text-ink-subtle">{g.note}</div>
                </div>
              </button>
            {/each}
          </div>
        </div>

        <!-- Windows 11 Native DWM Window Backdrop -->
        <div class="space-y-2">
          <div class="flex items-center justify-between gap-2">
            <span class="text-[12.5px] font-medium text-ink">Windows 11 原生窗口透底</span>
            <span class="font-mono text-[10.5px] {appStore.nativeBackdropActive ? 'text-ok' : 'text-ink-subtle'}">
              {appStore.nativeBackdropActive ? 'DWM 已生效' : appStore.settings.windowBackdrop === 'solid' ? '纯色模式' : '兼容回退'}
            </span>
          </div>
          <div class="grid grid-cols-3 gap-2">
            {#each [
              { id: 'acrylic', label: 'Acrylic', note: '液态玻璃透底' },
              { id: 'mica', label: 'Mica', note: '桌面壁纸云母' },
              { id: 'solid', label: '纯色渐变', note: '关闭系统透底' },
            ] as b}
              {@const active = appStore.settings.windowBackdrop === b.id}
              <button
                type="button"
                onclick={() => patch({ windowBackdrop: b.id as WindowBackdrop })}
                class="rounded-xl border px-2.5 py-2 text-left transition-colors cursor-pointer {active
                  ? 'border-accent bg-accent-soft ring-1 ring-accent/25'
                  : 'border-border bg-panel-alt hover:border-border-strong'}"
              >
                <div class="truncate text-[12px] font-semibold text-ink">{b.label}</div>
                <div class="truncate text-[10.5px] text-ink-subtle">{b.note}</div>
              </button>
            {/each}
          </div>
        </div>
      </div>
  </section>

  <!-- Floating Desktop Status Ball -->
  <FloatBallCard {isSimple} />

  <!-- Tray & Memory -->
  <section class="rounded-xl border border-border bg-panel p-5 space-y-4">
    <div class="flex items-center gap-2">
      <Minimize2 size={16} class="text-accent" />
      <h3 class="text-[14.5px] font-semibold text-ink">
        {isSimple ? '关窗习惯与省内存' : '托盘常驻与 WebView2 内存释放'}
      </h3>
    </div>

    <div class="flex items-start justify-between gap-4 border-t border-border pt-4">
      <div>
        <div class="text-[13px] font-medium text-ink">点右上角「×」时收到右下角托盘</div>
        <div class="text-[12px] text-ink-subtle">不会彻底退出软件，随时点托盘图标打开，右键还能快速切换场景或防休眠。</div>
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={appStore.settings.closeToTray}
        aria-label="点关闭按钮收到托盘"
        onclick={() => patch({ closeToTray: !appStore.settings.closeToTray })}
        class="relative mt-0.5 inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors cursor-pointer {appStore.settings.closeToTray ? 'bg-accent' : 'bg-border-strong'}"
      >
        <span class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform {appStore.settings.closeToTray ? 'translate-x-5.5' : 'translate-x-0.5'}"></span>
      </button>
    </div>

    <div class="flex items-start justify-between gap-4 border-t border-border pt-4 {appStore.settings.closeToTray ? '' : 'opacity-50'}">
      <div>
        <div class="flex items-center gap-2 text-[13px] font-medium text-ink">
          <span>{isSimple ? '收到托盘时自动释放界面内存' : '转入托盘时销毁 WebView2 窗口（极致省内存）'}</span>
          <span class="rounded-full bg-ok/15 px-2 py-0.5 text-[10px] font-medium text-ok">推荐</span>
        </div>
        <div class="text-[12px] text-ink-subtle">
          {isSimple
            ? '平时挂在后台只占约 2–3 MB 内存，完全不卡电脑；点托盘图标时 1 秒重新打开窗口。'
            : '开启后关窗会彻底销毁 WebView2，后台仅留纯 Rust 托盘进程（私有内存 ~2.2 MB）；单击托盘即时重建窗口。'}
        </div>
      </div>
      <button
        type="button"
        role="switch"
        disabled={!appStore.settings.closeToTray}
        aria-checked={appStore.settings.destroyWebviewOnClose}
        aria-label="收到托盘释放内存"
        onclick={() => patch({ destroyWebviewOnClose: !appStore.settings.destroyWebviewOnClose })}
        class="relative mt-0.5 inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors cursor-pointer disabled:cursor-not-allowed {appStore.settings.destroyWebviewOnClose ? 'bg-accent' : 'bg-border-strong'}"
      >
        <span class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform {appStore.settings.destroyWebviewOnClose ? 'translate-x-5.5' : 'translate-x-0.5'}"></span>
      </button>
    </div>
  </section>

  <!-- On-Demand UAC Elevation -->
  <section class="rounded-xl border border-border bg-panel p-5 space-y-4">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div class="flex items-center gap-2">
        <Shield size={16} class="text-accent" />
        <h3 class="text-[14.5px] font-semibold text-ink">
          {isSimple ? '管理员确认弹窗频率' : '按需提权（UAC）策略'}
        </h3>
      </div>
      <div class="flex items-center gap-2">
        {#if appStore.elevation.active && !appStore.elevation.isSelfElevated}
          <span class="font-mono text-[11.5px] text-ok">
            {isSimple ? `已授权 · 剩余 ${formatCountdown(appStore.elevation.remainingSecs)}` : `Worker PID ${appStore.elevation.workerPid} · 剩余 ${formatCountdown(appStore.elevation.remainingSecs)}`}
          </span>
          <button type="button" onclick={() => void appStore.lockElevation()} class="flex items-center gap-1 rounded-md border border-border bg-panel-alt px-2.5 py-1 text-[12px] font-medium text-ink hover:border-danger/50 hover:text-danger cursor-pointer">
            <Lock size={12.5} /><span>立即锁定</span>
          </button>
        {:else if !appStore.elevation.isSelfElevated && !isSimple}
          <button type="button" onclick={() => void appStore.unlockElevation()} disabled={!appStore.inTauri || !!appStore.busyLabel} class="flex items-center gap-1 rounded-md border border-border bg-panel-alt px-2.5 py-1 text-[12px] font-medium text-ink hover:border-accent cursor-pointer disabled:opacity-50">
            <Unlock size={12.5} /><span>手动解锁授权窗</span>
          </button>
        {/if}
      </div>
    </div>

    <div class="grid grid-cols-1 gap-2.5 border-t border-border pt-4 sm:grid-cols-2">
      <button
        type="button"
        onclick={() => setElevMode('window')}
        class="rounded-xl border p-3.5 text-left transition-colors cursor-pointer {appStore.settings.elevationMode === 'window'
          ? 'border-accent bg-accent-soft ring-1 ring-accent/25'
          : 'border-border bg-panel-alt hover:border-border-strong'}"
      >
        <div class="text-[13px] font-semibold text-ink">{isSimple ? '短时间内免重复弹窗（推荐）' : '短时授权窗（推荐）'}</div>
        <p class="mt-1 text-[11.5px] text-ink-subtle leading-relaxed">
          {isSimple
            ? '点一次“是”之后，几分钟内连续改多个设置不用反复弹窗确认，闲置后自动收回权限。'
            : '弹一次 UAC 后在空闲超时前复用受保护命名管道 Worker；主程序退出时自动销毁。'}
        </p>
      </button>

      <button
        type="button"
        onclick={() => setElevMode('single')}
        class="rounded-xl border p-3.5 text-left transition-colors cursor-pointer {appStore.settings.elevationMode === 'single'
          ? 'border-accent bg-accent-soft ring-1 ring-accent/25'
          : 'border-border bg-panel-alt hover:border-border-strong'}"
      >
        <div class="text-[13px] font-semibold text-ink">{isSimple ? '每次修改都弹窗确认（最严格）' : '严格单次授权'}</div>
        <p class="mt-1 text-[11.5px] text-ink-subtle leading-relaxed">
          {isSimple
            ? '每次修改系统级设置完成后立刻收回权限，适合很少改动、追求最高安全感。'
            : '每次特权操作独立提权并在执行结束后立即退出 Worker 进程。'}
        </p>
      </button>
    </div>

    {#if appStore.settings.elevationMode === 'window'}
      <div class="flex flex-wrap items-center justify-between gap-3 border-t border-border pt-3.5 text-[12.5px]">
        <span class="text-ink-muted">{isSimple ? '闲置多久后自动锁定权限' : '授权窗空闲自动退出时长'}</span>
        <div class="flex flex-wrap gap-1.5">
          {#each ttlChoices as c}
            <button
              type="button"
              onclick={() => patch({ elevationTtlSecs: c.secs })}
              class="rounded-md px-2.5 py-1 text-[12px] font-medium cursor-pointer {appStore.settings.elevationTtlSecs === c.secs
                ? 'bg-accent text-accent-ink'
                : 'bg-surface text-ink-muted ring-1 ring-border hover:text-ink'}"
            >
              {c.label}
            </button>
          {/each}
        </div>
      </div>
    {/if}

    {#if !isSimple}
      <div class="rounded-lg border border-border bg-surface/70 px-3.5 py-2.5 text-[11.5px] text-ink-subtle leading-relaxed">
        安全边界：提权 Worker 以 <code class="font-mono text-ink-muted">--elevated-worker</code> 无头模式启动（无 WebView2），命名管道启用 <code class="font-mono text-ink-muted">PIPE_REJECT_REMOTE_CLIENTS</code>、SDDL 仅允许 SYSTEM/Administrators/当前用户 SID、强校验父进程 PID 与 32 字节一次性 CSPRNG Token，且仅接受强类型白名单 Action，禁止任意 shell 命令透传。
      </div>
    {/if}
  </section>

  <!-- Config Backup Export / Import -->
  <section class="rounded-xl border border-border bg-panel p-5 space-y-3">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h3 class="text-[14px] font-semibold text-ink">配置备份与迁移（JSON 导入 / 导出）</h3>
        <p class="mt-0.5 text-[12px] text-ink-subtle">
          一键导出软件设置、常用收藏、外部绿色工具箱、自定义场景、WOL 目标、显示器预设与效率模式白名单；导入前会自动创建快照，支持一键回滚。
        </p>
      </div>
      <div class="flex items-center gap-2">
        <input
          bind:this={fileInputEl}
          type="file"
          accept=".json,application/json"
          onchange={onImportFile}
          class="hidden"
        />
        <button
          type="button"
          onclick={exportConfig}
          disabled={backupBusy || !appStore.inTauri}
          class="flex items-center gap-1.5 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12px] font-medium text-ink hover:border-accent disabled:opacity-50 cursor-pointer"
        >
          <Download size={13.5} />
          <span>导出备份</span>
        </button>
        <button
          type="button"
          onclick={() => fileInputEl?.click()}
          disabled={backupBusy || !appStore.inTauri}
          class="flex items-center gap-1.5 rounded-lg bg-accent px-3 py-1.5 text-[12px] font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
        >
          <Upload size={13.5} />
          <span>导入备份</span>
        </button>
      </div>
    </div>
  </section>

  <!-- Storage & LAN API (Expert mode only) -->
  {#if !isSimple}
    <div class="grid grid-cols-1 gap-4 md:grid-cols-2">
      <section class="rounded-xl border border-border bg-panel p-5 space-y-2.5">
        <div class="flex items-center gap-2">
          <Database size={16} class="text-accent" />
          <h3 class="text-[14px] font-semibold text-ink">本地 SQLite 存储</h3>
        </div>
        <div class="space-y-1.5 border-t border-border pt-3 text-[12px]">
          <div class="text-ink-subtle">数据库路径</div>
          <div class="break-all rounded bg-surface px-2.5 py-1.5 font-mono text-[11px] text-ink-muted ring-1 ring-border">
            {appStore.overview?.dbPath ?? '%LOCALAPPDATA%\\WinDeck\\windeck.db'}
          </div>
          <div class="flex justify-between pt-1 text-ink-subtle">
            <span>文件大小</span>
            <span class="font-mono text-ink">{appStore.overview ? formatBytes(appStore.overview.dbSizeBytes) : '—'}</span>
          </div>
          <div class="flex justify-between text-ink-subtle">
            <span>审计日志 / 快照</span>
            <span class="font-mono text-ink">{appStore.overview ? `${appStore.overview.auditCount} / ${appStore.overview.snapshotCount}` : '—'}</span>
          </div>
        </div>
      </section>

      <section class="rounded-xl border border-border bg-panel p-5 space-y-2.5">
        <div class="flex items-center justify-between">
          <div class="flex items-center gap-2">
            <Globe size={16} class="text-accent" />
            <h3 class="text-[14px] font-semibold text-ink">局域网 Web 接口（预留）</h3>
          </div>
          <span class="rounded bg-surface px-2 py-0.5 text-[10.5px] text-ink-subtle ring-1 ring-border">默认关闭</span>
        </div>
        <p class="border-t border-border pt-3 text-[12px] text-ink-subtle leading-relaxed">
          {en ? 'WinDeck’s LAN management interface is disabled. If you enable PC streaming, Sunshine runs its own service for your home network.' : 'WinDeck 的局域网管理接口默认关闭。开启电脑串流后，Sunshine 会单独运行服务，供家庭网络内的设备连接。'}
        </p>
      </section>
    </div>
  {:else}
    <div class="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-dashed border-border bg-surface/50 px-4 py-3 text-[12px] text-ink-subtle">
      <span>配置与撤销备份保存在本机。启用电脑串流时，Sunshine 会单独提供网络服务。</span>
      <button type="button" onclick={() => void appStore.setUiMode('expert')} class="shrink-0 font-medium text-accent hover:underline cursor-pointer">
        查看数据库路径与安全详情 →
      </button>
    </div>
  {/if}

  <details class="text-[12px] text-ink-subtle">
    <summary class="cursor-pointer">{en ? 'Input component license' : '输入组件许可'} · IceScreenTouch</summary>
    <pre class="whitespace-pre-wrap pt-2">{inputLicense}</pre>
  </details>
  <HmclPanel />
</div>
