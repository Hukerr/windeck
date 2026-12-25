<script lang="ts">
  import { onMount } from 'svelte';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import {
    ArrowLeft,
    ArrowUpCircle,
    Coffee,
    Copy,
    Lock,
    MemoryStick,
    Minus,
    Pin,
    RefreshCw,
    RotateCcw,
    Search,
    Shield,
    ShieldCheck,
    Square,
    Star,
    X,
  } from 'lucide-svelte';
  import { api } from '../lib/api';
  import { getModuleMeta } from '../lib/catalog';
  import { formatBytes, formatCountdown } from '../lib/format';
  import { getHubById } from '../lib/navigation';
  import { appStore } from '../lib/stores/app.svelte';
  import type { GlassTint } from '../lib/types';

  let refreshing = $state(false);
  let isMaximized = $state(false);

  let isGlassDark = $derived(appStore.resolvedTheme === 'dark');
  let currentMod = $derived(getModuleMeta(appStore.activeRoute));
  let activeHubObj = $derived(appStore.activeHub ? getHubById(appStore.activeHub) : null);
  let currentLoc = $derived(appStore.currentLocation);
  let activeFavRoute = $derived(currentLoc.feature?.route ?? currentLoc.advanced?.route ?? currentMod.id);
  let activeFavTab = $derived(
    currentLoc.feature
      ? currentLoc.feature.tab
      : currentLoc.advanced
        ? currentLoc.advanced.tab
        : appStore.resolvedTab,
  );
  let activeTitle = $derived(
    activeHubObj
      ? activeHubObj.label
      : appStore.activeRoute === 'overview'
        ? '首页工作台'
        : currentLoc.feature?.title ?? currentLoc.advanced?.label ?? currentMod.label,
  );
  let activeDesc = $derived(
    activeHubObj
      ? activeHubObj.shortDesc
      : currentLoc.feature?.desc ?? currentLoc.advanced?.desc ?? currentMod.shortDesc,
  );
  let isFav = $derived(appStore.isFavorite(activeFavRoute, activeFavTab));
  let awakeActive = $derived(
    appStore.overview ? appStore.overview.keepAwakeMode !== 'off' : false,
  );
  let updatePill = $derived.by(() => {
    const st = appStore.updateStatus;
    if (!st?.hasAvailableUpdate || !st.latest) return null;
    const tag = st.latest.latestTag;
    const downloading = ['fetching_checksum', 'downloading', 'verifying'].includes(
      st.download.phase,
    );
    return {
      tag,
      ready: st.isStagedReady,
      direct: st.download.canApply,
      downloading,
    };
  });
  let liveMem = $derived(
    appStore.memTick?.monitorEnabled && appStore.memTick?.showTopbarPill
      ? appStore.memTick
      : null,
  );
  let liveMemTone = $derived.by(() => {
    if (!liveMem) return 'text-ink-muted border-border bg-panel-alt';
    const pct = liveMem.current.loadPercent;
    const thr = liveMem.thresholdPercent;
    if (liveMem.autoReleaseEnabled && pct >= thr) {
      return 'text-danger border-danger/35 bg-danger/12';
    }
    if (pct >= Math.max(70, thr - 8)) {
      return 'text-warn border-warn/35 bg-warn/12';
    }
    return 'text-ink-muted border-border bg-panel-alt hover:text-ink';
  });

  const TINT_OPTIONS: { id: GlassTint; label: string; bg: string }[] = [
    { id: 'dusk', label: '深空暮蓝', bg: 'linear-gradient(135deg, #3e78c8 0%, #1b2c48 100%)' },
    { id: 'titanium', label: '烟熏钛金（纯中性）', bg: 'linear-gradient(135deg, #8d94a3 0%, #2d3038 100%)' },
    { id: 'warm', label: '暖夜曜石（暖珀）', bg: 'linear-gradient(135deg, #e08b63 0%, #422b22 100%)' },
  ];

  onMount(() => {
    if (!appStore.inTauri) return;
    const win = getCurrentWindow();
    let unlisten: (() => void) | null = null;
    void win
      .isMaximized()
      .then((v) => (isMaximized = v))
      .catch(() => {});
    void win
      .onResized(() => {
        void win
          .isMaximized()
          .then((v) => (isMaximized = v))
          .catch(() => {});
      })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});
    return () => {
      if (unlisten) unlisten();
    };
  });

  async function winMinimize() {
    if (!appStore.inTauri) return;
    await getCurrentWindow().minimize();
  }

  async function winToggleMaximize() {
    if (!appStore.inTauri) return;
    const win = getCurrentWindow();
    await win.toggleMaximize();
    isMaximized = await win.isMaximized().catch(() => !isMaximized);
  }

  async function winClose() {
    if (!appStore.inTauri) return;
    await getCurrentWindow().close();
  }

  function onHeaderDblClick(e: MouseEvent) {
    if (!appStore.inTauri) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest('button, input, select, a, [role="group"]')) return;
    void winToggleMaximize();
  }

  async function forceRefreshGlobal() {
    if (!appStore.inTauri || refreshing) return;
    refreshing = true;
    try {
      api.clearCache();
      await Promise.all([appStore.refreshOverview(true), appStore.refreshElevation()]);
    } finally {
      setTimeout(() => {
        refreshing = false;
      }, 280);
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<header
  data-tauri-drag-region
  ondblclick={onHeaderDblClick}
  class="wd-toolbar flex shrink-0 items-center justify-between gap-3 select-none"
>
  <!-- Left: Breadcrumb + favorite/pin + dark Liquid Glass 3-tint quick dots -->
  <div data-tauri-drag-region class="flex min-w-0 items-center gap-1.5">
    <div class="flex min-w-0 items-center gap-1.5 text-[12.5px]">
      {#if currentLoc.hub || currentLoc.advanced}
        <button type="button" onclick={() => appStore.returnToParentHub()}
          title={currentLoc.hub ? '返回分类目录（快捷键 Alt + ←）' : '返回首页工作台'}
          class="inline-flex min-w-0 items-center gap-2 rounded-full py-1.5 font-medium text-ink-muted hover:text-ink cursor-pointer">
          <ArrowLeft size={16} class="shrink-0" />
          <span class="truncate">{currentLoc.hub?.label ?? '首页工作台'}</span>
        </button>
      {:else}
        <h1 class="pointer-events-none truncate font-semibold tracking-tight text-ink">{activeTitle}</h1>
      {/if}
    </div>

    {#if !currentLoc.hub && !currentLoc.advanced && !activeHubObj && appStore.activeRoute !== 'overview' && appStore.activeRoute !== 'settings'}
      <button
        type="button"
        onclick={() =>
          void appStore.toggleFavorite({
            route: activeFavRoute,
            tab: activeFavTab,
            label: activeTitle,
            desc: activeDesc,
          })}
        title={isFav ? '取消收藏该功能' : '收藏到首页「我的常用」'}
        class="rounded-md p-1 hover:bg-panel-alt cursor-pointer {isFav
          ? 'text-warn'
          : 'text-ink-subtle hover:text-ink'}"
      >
        <Star size={13.5} fill={isFav ? 'currentColor' : 'none'} />
      </button>
    {/if}
    {#if !activeHubObj && appStore.activeRoute !== 'overview' && appStore.activeRoute !== 'settings'}
      <button
        type="button"
        onclick={() => void appStore.createDesktopShortcut(activeFavRoute, activeFavTab, activeTitle)}
        disabled={!appStore.inTauri}
        title="在桌面创建直达此功能的快捷方式（--open）"
        class="rounded-md p-1 text-ink-subtle hover:bg-panel-alt hover:text-ink disabled:opacity-40 cursor-pointer"
      >
        <Pin size={13} />
      </button>
    {/if}

    {#if isGlassDark}
      <div
        class="wd-tints ml-2 hidden items-center gap-2.5 border-l border-border pl-3 lg:flex"
        role="group"
        aria-label="暗玻璃底光"
        title="切换暗色液态玻璃底光"
      >
        {#each TINT_OPTIONS as opt}
          {@const selected = appStore.settings.glassTint === opt.id}
          <button
            type="button"
            onclick={() => void appStore.setGlassTint(opt.id)}
            title={`底光：${opt.label}`}
            aria-label={`底光：${opt.label}`}
            aria-pressed={selected}
            class="h-[12px] w-[12px] rounded-full transition-transform hover:scale-115 cursor-pointer {selected
              ? 'ring-2 ring-white/85 ring-offset-1 ring-offset-black/40'
              : 'ring-1 ring-white/28 opacity-80 hover:opacity-100'}"
            style="background: {opt.bg};"
          ></button>
        {/each}
      </div>
    {/if}
  </div>

  <!-- Center: Global Search Trigger (Ctrl+K) -->
  <button
    type="button"
    onclick={() => (appStore.paletteOpen = true)}
    class="wd-search group flex min-w-9 items-center justify-between gap-2 rounded-full border border-border px-3.5 text-[12px] text-ink-subtle hover:border-border-strong hover:text-ink-muted cursor-pointer"
  >
    <span class="flex items-center gap-2 truncate">
      <Search size={15} class="shrink-0 group-hover:text-ink" />
      <span class="truncate">搜索功能、设置或工具…</span>
    </span>
    <kbd class="hidden shrink-0 rounded-[5px] border border-border bg-panel/70 px-1.5 py-0.5 font-mono text-[10px] text-ink-subtle sm:inline">
      Ctrl K
    </kbd>
  </button>

  <!-- Right: Single global controls + Windows-style frameless window buttons -->
  <div class="flex shrink-0 items-center gap-1.5">
    <!-- Single Global Simple / Expert Switch -->
    <div
      class="wd-seg flex items-center rounded-[10px] p-[3px] text-[11.5px]"
      role="group"
      aria-label="界面复杂度模式"
      title="全局切换「简单模式 / 专业模式」"
    >
      <button
        type="button"
        onclick={() => void appStore.setUiMode('simple')}
        class="rounded-[6px] px-2.5 py-[3px] font-medium cursor-pointer {appStore.settings.uiMode === 'simple'
          ? 'wd-seg-active text-ink'
          : 'text-ink-subtle hover:text-ink'}"
      >
        简单
      </button>
      <button
        type="button"
        onclick={() => void appStore.setUiMode('expert')}
        class="rounded-[6px] px-2.5 py-[3px] font-medium cursor-pointer {appStore.settings.uiMode === 'expert'
          ? 'wd-seg-active text-ink'
          : 'text-ink-subtle hover:text-ink'}"
      >
        专业
      </button>
    </div>

    {#if updatePill}
      <button
        type="button"
        onclick={() => appStore.navigate('settings', 'update')}
        title={updatePill.ready
          ? `WinDeck ${updatePill.tag} · SHA-256 ✓`
          : updatePill.downloading
            ? `正在后台静默预下载 WinDeck ${updatePill.tag} · 点击查看进度`
            : `发现 WinDeck 新版本 ${updatePill.tag} · 点击查看更新说明`}
        class="inline-flex items-center gap-1 rounded-full border px-2 py-0.5 text-[11px] font-medium transition-opacity hover:opacity-90 cursor-pointer {updatePill.ready
          ? 'border-ok/40 bg-ok/14 text-ok'
          : 'border-accent/35 bg-accent-soft text-accent'}"
      >
        {#if updatePill.ready}
          <RotateCcw size={11.5} class="shrink-0" />
          <span class="font-mono">{updatePill.tag}</span>
          <span class="hidden xl:inline">{updatePill.direct ? '可重启更新' : '查看更新方式'}</span>
        {:else if updatePill.downloading}
          <RefreshCw size={11} class="shrink-0 animate-spin" />
          <span class="hidden xl:inline">预下载</span>
          <span class="font-mono">{updatePill.tag}</span>
        {:else}
          <ArrowUpCircle size={11.5} class="shrink-0" />
          <span class="font-mono">{updatePill.tag}</span>
        {/if}
      </button>
    {/if}

    {#if liveMem}
      <button
        type="button"
        onclick={() => appStore.navigate('hardware', 'memory')}
        title={`实时内存：${formatBytes(liveMem.current.usedBytes)} / ${formatBytes(liveMem.current.totalBytes)} (${liveMem.current.loadPercent}%)${liveMem.autoReleaseEnabled ? ` · 自动释放阈值 ≥${liveMem.thresholdPercent}%` : ''} · 点击打开监控`}
        class="hidden items-center gap-1 rounded-[8px] border px-2 py-1 font-mono text-[11px] font-medium tabular-nums cursor-pointer xl:inline-flex {liveMemTone}"
      >
        <MemoryStick size={12} />
        <span>{liveMem.current.loadPercent}%</span>
      </button>
    {/if}

    {#if awakeActive}
      <button
        type="button"
        onclick={() => appStore.setKeepAwake('off')}
        title="点击关闭临时防休眠"
        class="flex items-center gap-1 rounded-full border border-warn/30 bg-warn/12 px-2 py-1 text-[11px] font-medium text-warn hover:opacity-85 cursor-pointer"
      >
        <Coffee size={12} />
        <span class="hidden xl:inline">
          {appStore.overview?.keepAwakeMode === 'system_and_display' ? '常亮' : '防休眠'}
        </span>
      </button>
    {/if}

    <!-- Quiet Elevation Status (replaces loud green bordered pill) -->
    {#if appStore.elevation.isSelfElevated}
      <span
        class="hidden items-center gap-1 rounded-full bg-ok/12 px-2 py-1 text-[11px] font-medium text-ok md:inline-flex"
        title="主进程当前已以管理员身份运行"
      >
        <ShieldCheck size={12.5} />
        <span class="hidden 2xl:inline">管理员</span>
      </span>
    {:else if appStore.elevation.active}
      <div class="flex items-center overflow-hidden rounded-full border border-ok/30 bg-ok/12 text-[11px]">
        <span class="flex items-center gap-1 px-2 py-0.5 font-mono font-medium text-ok tabular-nums">
          <span class="h-1.5 w-1.5 rounded-full bg-ok animate-pulse"></span>
          <span>{formatCountdown(appStore.elevation.remainingSecs)}</span>
        </span>
        <button
          type="button"
          onclick={() => appStore.lockElevation()}
          title="立即锁定并销毁提权 Worker"
          class="flex items-center border-l border-ok/25 px-1.5 py-0.5 text-ok hover:bg-ok/20 cursor-pointer"
        >
          <Lock size={11} />
        </button>
      </div>
    {:else}
      <button
        type="button"
        onclick={() => appStore.unlockElevation()}
        disabled={!appStore.inTauri || !!appStore.busyLabel}
        title="标准权限 — 点击开启按需管理员授权窗（将弹一次 UAC）"
        class="hidden h-7 items-center gap-1 rounded-[8px] border border-border bg-panel-alt px-2 text-[11px] font-medium text-ink-muted hover:border-border-strong hover:text-ink disabled:opacity-50 cursor-pointer md:inline-flex"
      >
        <Shield size={12.5} />
        <span class="hidden xl:inline">提权</span>
      </button>
    {/if}

    <button
      type="button"
      onclick={() => void forceRefreshGlobal()}
      disabled={!appStore.inTauri || refreshing}
      title="清空快照缓存并立即刷新本机状态"
      class="flex h-7 w-7 items-center justify-center rounded-[7px] text-ink-muted hover:bg-panel-alt hover:text-ink disabled:opacity-40 cursor-pointer"
    >
      <RefreshCw size={13} class={refreshing ? 'animate-spin text-accent' : ''} />
    </button>

    <!-- Windows-style integrated window controls (─ ▢ ×) -->
    <div
      class="ml-1 flex items-center gap-0.5 border-l border-border pl-1"
      aria-label="窗口控制"
    >
      <button
        type="button"
        onclick={() => void winMinimize()}
        disabled={!appStore.inTauri}
        title="最小化"
        aria-label="最小化"
        class="flex h-8 w-8 items-center justify-center rounded-[7px] text-ink-muted hover:bg-panel-alt hover:text-ink disabled:opacity-45 cursor-pointer"
      >
        <Minus size={13} />
      </button>
      <button
        type="button"
        onclick={() => void winToggleMaximize()}
        disabled={!appStore.inTauri}
        title={isMaximized ? '向下还原' : '最大化'}
        aria-label={isMaximized ? '向下还原' : '最大化'}
        class="flex h-8 w-8 items-center justify-center rounded-[7px] text-ink-muted hover:bg-panel-alt hover:text-ink disabled:opacity-45 cursor-pointer"
      >
        {#if isMaximized}
          <Copy size={11} class="rotate-180" />
        {:else}
          <Square size={11} />
        {/if}
      </button>
      <button
        type="button"
        onclick={() => void winClose()}
        disabled={!appStore.inTauri}
        title={appStore.settings.closeToTray ? '关闭窗口并收到右下角托盘' : '关闭并退出 WinDeck'}
        aria-label="关闭"
        class="flex h-8 w-8 items-center justify-center rounded-[7px] text-ink-muted hover:bg-[#e81123] hover:text-white disabled:opacity-45 cursor-pointer"
      >
        <X size={13.5} />
      </button>
    </div>
  </div>
</header>
