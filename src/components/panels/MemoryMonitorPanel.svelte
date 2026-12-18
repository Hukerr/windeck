<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import {
    Activity,
    AlertTriangle,
    BookOpen,
    CheckCircle2,
    ChevronDown,
    ChevronRight,
    Clock,
    Plus,
    RefreshCw,
    Shield,
    ShieldCheck,
    Trash2,
    X,
  } from 'lucide-svelte';
  import CommitGuardPanel from './CommitGuardPanel.svelte';
  import FloatBallCard from './FloatBallCard.svelte';
  import { api, formatApiError } from '../../lib/api';
  import { formatBytes, formatCountdown } from '../../lib/format';
  import { appStore } from '../../lib/stores/app.svelte';
  import type {
    MemoryGuardConfig,
    MemoryGuardEvent,
    MemoryGuardStatus,
    MemorySamplePoint,
    MemorySnapshot,
  } from '../../lib/types';

  let { isSimple }: { isSimple: boolean } = $props();

  const MAX_CHART_POINTS = 120;
  const CHART_W = 640;
  const CHART_H = 148;
  const PAD_L = 34;
  const PAD_R = 12;
  const PAD_T = 10;
  const PAD_B = 18;

  let guard = $state<MemoryGuardStatus | null>(null);
  let samples = $state<MemorySamplePoint[]>([]);
  let events = $state<MemoryGuardEvent[]>([]);
  let memSnap = $state<MemorySnapshot | null>(null);
  let memLoading = $state(false);
  let memBusy = $state(false);
  let savingCfg = $state(false);
  let elevRestartBusy = $state(false);
  let memQuery = $state('');
  let excludeDraft = $state('');
  let showPrinciple = $state(false);

  // Local slider draft for silky dragging before committing to SQLite.
  let thresholdDraft = $state(85);
  let draggingThreshold = false;
  let lastAppliedTs = 0;
  let procRefreshTimer: ReturnType<typeof setInterval> | null = null;

  const intervalChoices = [1, 2, 5, 10];
  const thresholdPresets = [70, 75, 80, 85, 90];
  const sustainChoices = [
    { secs: 0, label: '立即' },
    { secs: 4, label: '4 秒' },
    { secs: 6, label: '6 秒（推荐）' },
    { secs: 15, label: '15 秒' },
    { secs: 30, label: '30 秒' },
  ];
  const cooldownChoices = [
    { secs: 60, label: '1 分钟' },
    { secs: 180, label: '3 分钟（推荐）' },
    { secs: 300, label: '5 分钟' },
    { secs: 600, label: '10 分钟' },
    { secs: 1800, label: '30 分钟' },
  ];

  let cfg = $derived(guard?.config ?? null);
  let liveCur = $derived(guard?.current ?? null);
  let loadPct = $derived(liveCur?.loadPercent ?? memSnap?.loadPercent ?? 0);
  let usedBytes = $derived(liveCur?.usedBytes ?? memSnap?.usedBytes ?? 0);
  let availBytes = $derived(liveCur?.availableBytes ?? memSnap?.availableBytes ?? 0);
  let totalBytes = $derived(liveCur?.totalBytes ?? memSnap?.totalBytes ?? 0);
  let cacheBytes = $derived(liveCur?.cacheBytes ?? 0);
  let commitBytes = $derived(liveCur?.commitBytes ?? memSnap?.commitTotalBytes ?? 0);
  // The physical RAM ratio here is only for the paging warning when trimming.
  let commitRatio = $derived(totalBytes > 0 ? commitBytes / totalBytes : 0);
  let lowThresholdRisk = $derived.by(() => {
    if (!cfg?.autoReleaseEnabled) return false;
    const trimsWs = cfg.releaseMode === 'both' || cfg.releaseMode === 'working_set';
    if (!trimsWs) return false;
    return (
      cfg.thresholdPercent <= 75 ||
      (commitRatio >= 1.4 && loadPct >= cfg.thresholdPercent - 5 && cfg.thresholdPercent < 85)
    );
  });

  let modeNeedsAdmin = $derived(
    !!cfg && (cfg.releaseMode === 'both' || cfg.releaseMode === 'standby'),
  );
  let displayThreshold = $derived(draggingThreshold ? thresholdDraft : (cfg?.thresholdPercent ?? 85));

  let loadToneText = $derived.by(() => {
    if (cfg?.autoReleaseEnabled && loadPct >= displayThreshold) return 'text-danger';
    if (loadPct >= Math.max(70, displayThreshold - 8)) return 'text-warn';
    return 'text-accent';
  });

  let loadBarColor = $derived.by(() => {
    if (cfg?.autoReleaseEnabled && loadPct >= displayThreshold) return 'bg-danger';
    if (loadPct >= Math.max(70, displayThreshold - 8)) return 'bg-warn';
    return 'bg-accent';
  });

  let filteredMemProcs = $derived.by(() => {
    const list = memSnap?.topProcesses ?? [];
    const q = memQuery.trim().toLowerCase();
    if (!q) return list;
    return list.filter(
      (p) => p.name.toLowerCase().includes(q) || String(p.pid).includes(q),
    );
  });

  let chartGeometry = $derived.by(() => {
    const innerW = CHART_W - PAD_L - PAD_R;
    const innerH = CHART_H - PAD_T - PAD_B;
    const pts = samples.length > 0 ? samples : liveCur ? [liveCur] : [];
    const n = pts.length;
    const yOf = (pct: number) => {
      const clamped = Math.max(0, Math.min(100, pct));
      return PAD_T + innerH * (1 - clamped / 100);
    };
    const coords = pts.map((p, idx) => {
      const x =
        n <= 1
          ? PAD_L + innerW
          : PAD_L + (idx / (Math.max(n, 2) - 1)) * innerW;
      return { x, y: yOf(p.loadPercent), released: p.released, pct: p.loadPercent };
    });
    const linePoints =
      coords.length === 1
        ? `${PAD_L.toFixed(1)},${coords[0].y.toFixed(1)} ${coords[0].x.toFixed(1)},${coords[0].y.toFixed(1)}`
        : coords.map((c) => `${c.x.toFixed(1)},${c.y.toFixed(1)}`).join(' ');
    const baseY = (PAD_T + innerH).toFixed(1);
    const areaPath =
      coords.length === 0
        ? ''
        : coords.length === 1
          ? `M ${PAD_L.toFixed(1)} ${baseY} L ${PAD_L.toFixed(1)} ${coords[0].y.toFixed(1)} L ${coords[0].x.toFixed(1)} ${coords[0].y.toFixed(1)} L ${coords[0].x.toFixed(1)} ${baseY} Z`
          : `M ${coords[0].x.toFixed(1)} ${baseY} ` +
            coords.map((c) => `L ${c.x.toFixed(1)} ${c.y.toFixed(1)}`).join(' ') +
            ` L ${coords[coords.length - 1].x.toFixed(1)} ${baseY} Z`;
    const releaseMarkers = coords.filter((c) => c.released);
    const thrY = yOf(displayThreshold);
    const spanSecs = Math.max(0, (n - 1) * (cfg?.sampleIntervalSecs ?? 2));
    return {
      innerW,
      innerH,
      linePoints,
      areaPath,
      releaseMarkers,
      thrY,
      y50: yOf(50),
      y0: yOf(0),
      y100: yOf(100),
      spanSecs,
      count: n,
    };
  });

  function formatSpanLabel(secs: number): string {
    if (secs <= 0) return '刚采样';
    if (secs < 60) return `最近 ${secs} 秒`;
    const m = Math.floor(secs / 60);
    const s = secs % 60;
    return s > 0 ? `最近 ${m} 分 ${s} 秒` : `最近 ${m} 分钟`;
  }

  function isExcludedProcess(name: string): boolean {
    const list = cfg?.excludeProcesses ?? [];
    const low = name.toLowerCase();
    const stem = low.endsWith('.exe') ? low.slice(0, -4) : low;
    return list.some((ex) => {
      const e = ex.trim().toLowerCase();
      return e === low || e === stem;
    });
  }

  function syncTopbarTick(st: MemoryGuardStatus) {
    appStore.memTick = {
      running: st.running,
      monitorEnabled: st.config.monitorEnabled,
      autoReleaseEnabled: st.config.autoReleaseEnabled,
      thresholdPercent: st.config.thresholdPercent,
      showTopbarPill: st.config.showTopbarPill,
      showTrayPercent: st.config.showTrayPercent,
      canSilentDeepRelease: st.canSilentDeepRelease,
      isSelfElevated: st.isSelfElevated,
      current: st.current,
      aboveThresholdSecs: st.aboveThresholdSecs,
      cooldownRemainingSecs: st.cooldownRemainingSecs,
      totalAutoReleases: st.totalAutoReleases,
      totalFreedBytes: st.totalFreedBytes,
      newEvent: null,
    };
  }

  function applyGuardStatus(st: MemoryGuardStatus) {
    guard = st;
    samples = st.samples.slice(-MAX_CHART_POINTS);
    events = st.events;
    if (!draggingThreshold) {
      thresholdDraft = st.config.thresholdPercent;
    }
    if (samples.length > 0) {
      lastAppliedTs = samples[samples.length - 1].tsMs;
    }
    syncTopbarTick(st);
  }

  async function loadGuard() {
    if (!appStore.inTauri) return;
    try {
      const st = await api.getMemoryGuardStatus();
      applyGuardStatus(st);
    } catch (err) {
      appStore.pushToast('error', `读取内存守护状态失败：${formatApiError(err)}`);
    }
  }

  async function loadMemory(silent = false) {
    if (!appStore.inTauri) return;
    if (!silent) memLoading = true;
    try {
      memSnap = await api.getMemorySnapshot();
    } catch (err) {
      if (!silent) {
        appStore.pushToast('error', `读取内存进程列表失败：${formatApiError(err)}`);
      }
    } finally {
      if (!silent) memLoading = false;
    }
  }

  async function patchConfig(partial: Partial<MemoryGuardConfig>, toastMsg?: string) {
    if (!appStore.inTauri || !cfg || savingCfg) return;
    savingCfg = true;
    try {
      const next: MemoryGuardConfig = { ...cfg, ...partial };
      const st = await api.saveMemoryGuardConfig(next);
      applyGuardStatus(st);
      if (toastMsg) appStore.pushToast('ok', toastMsg);
    } catch (err) {
      appStore.pushToast('error', `保存内存监控配置失败：${formatApiError(err)}`);
    } finally {
      savingCfg = false;
    }
  }

  async function toggleExcludeProcess(procName: string) {
    if (!cfg) return;
    const clean = procName.trim();
    if (!clean) return;
    const exists = isExcludedProcess(clean);
    const low = clean.toLowerCase();
    const stem = low.endsWith('.exe') ? low.slice(0, -4) : low;
    const nextList = exists
      ? cfg.excludeProcesses.filter((x) => {
          const xl = x.trim().toLowerCase();
          return xl !== low && xl !== stem;
        })
      : [...cfg.excludeProcesses, clean];
    await patchConfig(
      { excludeProcesses: nextList },
      exists ? `已将「${clean}」移出免整理白名单` : `已保护「${clean}」（整理内存时跳过）`,
    );
  }

  async function addExcludeFromInput() {
    if (!cfg) return;
    const tokens = excludeDraft
      .split(/[,，;\s]+/)
      .map((s) => s.trim())
      .filter(Boolean);
    if (tokens.length === 0) return;
    excludeDraft = '';
    const merged = [...cfg.excludeProcesses];
    for (const t of tokens) {
      if (!merged.some((x) => x.toLowerCase() === t.toLowerCase())) {
        merged.push(t);
      }
    }
    await patchConfig({ excludeProcesses: merged }, '已更新免整理进程白名单');
  }

  async function optimizeMemory(mode: 'working_set' | 'standby' | 'both') {
    if (!appStore.inTauri || memBusy) return;
    memBusy = true;
    appStore.busyLabel =
      mode === 'both'
        ? '正在执行深度释放（整理工作集 + 清空备用列表）…'
        : mode === 'standby'
          ? '正在释放系统备用内存列表…'
          : '正在温和整理进程工作集…';
    try {
      const res = await api.executeAction('hardware.memory.optimize', { mode });
      appStore.pushToast('ok', res.message);
      await Promise.all([
        loadGuard(),
        loadMemory(true),
        appStore.refreshOverview(true),
        appStore.refreshElevation(),
      ]);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      memBusy = false;
      appStore.busyLabel = null;
    }
  }

  async function clearEvents() {
    if (!appStore.inTauri) return;
    try {
      await api.clearMemoryGuardEvents();
      await loadGuard();
      appStore.pushToast('ok', '已清空自动释放历史记录');
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    }
  }

  async function relaunchAsAdmin() {
    if (!appStore.inTauri || elevRestartBusy) return;
    elevRestartBusy = true;
    try {
      const msg = await api.restartAsAdmin('hardware:memory');
      appStore.pushToast('ok', msg);
    } catch (err) {
      elevRestartBusy = false;
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  function modeBadgeLabel(mode: string): string {
    if (mode === 'both') return '深度释放';
    if (mode === 'standby') return '备用列表';
    if (mode === 'working_set') return '工作集整理';
    return '已跳过';
  }

  // Subscribe reactively to the single Rust-pushed `windeck://mem-tick` stream (0 extra IPC!).
  $effect(() => {
    const tick = appStore.memTick;
    if (!tick || !guard) return;
    if (tick.current.tsMs === lastAppliedTs && tick.running === guard.running) return;
    lastAppliedTs = tick.current.tsMs;
    guard = {
      ...guard,
      running: tick.running,
      canSilentDeepRelease: tick.canSilentDeepRelease,
      isSelfElevated: tick.isSelfElevated,
      current: tick.current,
      aboveThresholdSecs: tick.aboveThresholdSecs,
      cooldownRemainingSecs: tick.cooldownRemainingSecs,
      totalAutoReleases: tick.totalAutoReleases,
      totalFreedBytes: tick.totalFreedBytes,
    };
    if (tick.running) {
      const next = [...samples, tick.current];
      samples = next.length > MAX_CHART_POINTS ? next.slice(next.length - MAX_CHART_POINTS) : next;
    }
    if (tick.newEvent && !events.some((e) => e.id === tick.newEvent!.id)) {
      events = [tick.newEvent, ...events].slice(0, 20);
      void loadMemory(true);
    }
  });

  // Refresh Top 40 process table every 4s ONLY while this panel is mounted AND continuous monitor is ON.
  $effect(() => {
    const active = !!cfg?.monitorEnabled && appStore.inTauri;
    if (procRefreshTimer !== null) {
      clearInterval(procRefreshTimer);
      procRefreshTimer = null;
    }
    if (active) {
      procRefreshTimer = setInterval(() => {
        if (!memBusy && !memLoading) void loadMemory(true);
      }, 4000);
    }
    return () => {
      if (procRefreshTimer !== null) {
        clearInterval(procRefreshTimer);
        procRefreshTimer = null;
      }
    };
  });

  onMount(() => {
    void Promise.all([loadGuard(), loadMemory()]);
  });

  onDestroy(() => {
    if (procRefreshTimer !== null) {
      clearInterval(procRefreshTimer);
      procRefreshTimer = null;
    }
  });
</script>

<div class="space-y-4">
  <CommitGuardPanel />

  <!-- 1. Continuous Monitor Hero + Live SVG Chart -->
  <section class="rounded-xl border border-border bg-panel p-4 space-y-4">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div class="space-y-0.5">
        <div class="flex flex-wrap items-center gap-2">
          <h3 class="text-[14.5px] font-semibold text-ink">物理内存持续监控与释放</h3>
          {#if cfg?.monitorEnabled}
            <span class="inline-flex items-center gap-1.5 rounded-full bg-ok/15 px-2 py-0.5 text-[10.5px] font-medium text-ok">
              <span class="h-1.5 w-1.5 rounded-full bg-ok animate-pulse"></span>
              <span>后台监控中 · 每 {cfg.sampleIntervalSecs}s</span>
            </span>
          {:else}
            <span class="rounded-full bg-surface px-2 py-0.5 text-[10.5px] text-ink-subtle ring-1 ring-border">
              按需采样（未开后台）
            </span>
          {/if}
        </div>
        <p class="text-[12px] text-ink-subtle">
          {isSimple
            ? '物理内存监控可在托盘运行。整理工作集无法可靠缓解提交内存耗尽。'
            : '物理内存曲线保留最近 120 次采样。自动释放只参考物理内存使用率。'}
        </p>
      </div>

      <!-- Continuous Monitor Switch -->
      <div class="flex flex-wrap items-center gap-2.5">
        {#if cfg?.monitorEnabled}
          <div class="flex items-center gap-1 rounded-lg border border-border bg-surface p-0.5 text-[11px]">
            {#each intervalChoices as sec}
              <button
                type="button"
                disabled={savingCfg}
                onclick={() => void patchConfig({ sampleIntervalSecs: sec })}
                class="rounded-md px-2 py-0.5 font-mono font-medium cursor-pointer {cfg.sampleIntervalSecs === sec
                  ? 'bg-panel text-ink shadow-2xs ring-1 ring-border'
                  : 'text-ink-subtle hover:text-ink'}"
              >
                {sec}s
              </button>
            {/each}
          </div>
        {/if}

        <label class="flex items-center gap-2 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12px] font-medium text-ink cursor-pointer select-none">
          <span>持续后台监控</span>
          <button
            type="button"
            role="switch"
            aria-checked={!!cfg?.monitorEnabled}
            aria-label="开启或关闭持续后台内存监控"
            disabled={!cfg || savingCfg}
            onclick={() =>
              void patchConfig(
                cfg?.monitorEnabled
                  ? { monitorEnabled: false, autoReleaseEnabled: false }
                  : { monitorEnabled: true },
                cfg?.monitorEnabled ? '已关闭物理内存监控' : '已开启物理内存监控',
              )}
            class="relative inline-flex h-5 w-9 shrink-0 items-center rounded-full transition-colors cursor-pointer disabled:opacity-50 {cfg?.monitorEnabled
              ? 'bg-accent'
              : 'bg-border-strong'}"
          >
            <span
              class="inline-block h-3.5 w-3.5 transform rounded-full bg-white shadow-xs transition-transform {cfg?.monitorEnabled
                ? 'translate-x-4.5'
                : 'translate-x-0.5'}"
            ></span>
          </button>
        </label>
      </div>
    </div>

    <!-- KPI Cards -->
    <div class="grid gap-3 sm:grid-cols-2 {isSimple && commitRatio < 1.35 ? 'lg:grid-cols-3' : 'lg:grid-cols-4'}">
      <div class="rounded-lg border border-border bg-surface/65 p-3">
        <div class="flex items-center justify-between text-[11.5px] text-ink-subtle">
          <span>已用物理内存 / 占用率</span>
          {#if cfg?.autoReleaseEnabled}
            <span class="font-mono text-[10.5px] text-warn">阈值 {displayThreshold}%</span>
          {/if}
        </div>
        <div class="mt-1 flex items-baseline gap-1.5 font-mono tabular-nums">
          <span class="text-[18px] font-semibold text-ink">{formatBytes(usedBytes)}</span>
          <span class="text-[13.5px] font-semibold {loadToneText}">({loadPct}%)</span>
        </div>
        <!-- Usage Progress Bar with Threshold Marker -->
        <div class="relative mt-2 h-1.5 w-full overflow-visible rounded-full bg-border">
          <div
            class="h-full rounded-full transition-[width] duration-300 ease-out {loadBarColor}"
            style="width: {Math.min(100, Math.max(0, loadPct))}%"
          ></div>
          {#if cfg?.autoReleaseEnabled}
            <span
              class="pointer-events-none absolute -top-0.5 h-2.5 w-0.5 rounded-full bg-warn"
              style="left: {displayThreshold}%"
              title={`自动释放阈值 ${displayThreshold}%`}
            ></span>
          {/if}
        </div>
      </div>

      <div class="rounded-lg border border-border bg-surface/65 p-3">
        <div class="text-[11.5px] text-ink-subtle">当前可用物理内存</div>
        <div class="mt-1 font-mono text-[18px] font-semibold tabular-nums text-ok">
          {formatBytes(availBytes)}
        </div>
        <div class="mt-1 text-[11px] text-ink-subtle tabular-nums">
          含系统文件缓存 {formatBytes(cacheBytes)}
        </div>
      </div>

      <div class="rounded-lg border border-border bg-surface/65 p-3">
        <div class="text-[11.5px] text-ink-subtle">总物理内存 / 活动进程</div>
        <div class="mt-1 font-mono text-[18px] font-semibold tabular-nums text-ink">
          {formatBytes(totalBytes)}
          {#if memSnap}
            <span class="text-[12px] font-normal text-ink-subtle">· {memSnap.processCount}</span>
          {/if}
        </div>
        <div class="mt-1 text-[11px] text-ink-subtle tabular-nums">
          {#if guard && guard.totalAutoReleases > 0}
            累计自动释放 {guard.totalAutoReleases} 次（约 {formatBytes(guard.totalFreedBytes)}）
          {:else}
            单机纯本地监控，零联网
          {/if}
        </div>
      </div>

      {#if !isSimple || commitRatio >= 1.35}
        <div class="rounded-lg border {commitRatio >= 1.45 ? 'border-warn/45 bg-warn/8' : 'border-border bg-surface/65'} p-3">
          <div class="flex items-center justify-between text-[11.5px] text-ink-subtle">
            <span>已提交 / 物理容量（换页参考）</span>
            {#if commitRatio >= 1.35}
              <span class="font-mono text-[10.5px] text-warn">{commitRatio.toFixed(2)}× 物理</span>
            {/if}
          </div>
          <div class="mt-1 font-mono text-[13.5px] font-semibold tabular-nums {commitRatio >= 1.45 ? 'text-warn' : 'text-ink'}">
            {formatBytes(commitBytes)} / {formatBytes(totalBytes)}
          </div>
          {#if !isSimple && memSnap}
            <div class="mt-1.5 font-mono text-[10.5px] text-ink-subtle tabular-nums">
              内核池：{formatBytes(memSnap.pagedPoolBytes)} 分页 + {formatBytes(memSnap.nonPagedPoolBytes)} 非分页
            </div>
          {:else if commitRatio >= 1.35}
            <button
              type="button"
              onclick={() => appStore.navigate('hardware', 'cpu', 'CPU 防卡顿')}
              class="mt-1 text-[10.5px] font-medium text-accent hover:underline cursor-pointer"
            >
              提交偏高 · 查看分组排行 →
            </button>
          {/if}
        </div>
      {/if}
    </div>

    <!-- Live SVG Area Chart -->
    <div class="rounded-xl border border-border bg-surface/55 p-3 space-y-2">
      <div class="flex flex-wrap items-center justify-between gap-2 text-[11.5px]">
        <div class="flex items-center gap-2 text-ink-muted">
          <Activity size={13.5} class="text-accent" />
          <span class="font-medium text-ink">实时内存占用曲线</span>
          <span class="text-ink-subtle tabular-nums">
            （{formatSpanLabel(chartGeometry.spanSecs)} · {chartGeometry.count}/{MAX_CHART_POINTS} 点）
          </span>
        </div>
        <div class="flex flex-wrap items-center gap-3 text-[10.5px] text-ink-subtle">
          <span class="inline-flex items-center gap-1">
            <span class="inline-block h-2 w-2 rounded-full bg-accent"></span>
            占用率 %
          </span>
          {#if cfg?.autoReleaseEnabled}
            <span class="inline-flex items-center gap-1 text-warn">
              <span class="inline-block h-0.5 w-3 border-t border-dashed border-warn"></span>
              阈值 {displayThreshold}%
            </span>
          {/if}
          {#if chartGeometry.releaseMarkers.length > 0}
            <span class="inline-flex items-center gap-1 text-ok">
              <span class="inline-block h-2 w-2 rounded-full bg-ok"></span>
              释放点
            </span>
          {/if}
        </div>
      </div>

      <svg
        viewBox="0 0 {CHART_W} {CHART_H}"
        class="h-36 w-full select-none overflow-visible"
        role="img"
        aria-label="物理内存实时占用率曲线"
      >
        <defs>
          <linearGradient id="memAreaGrad" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stop-color="var(--accent-main)" stop-opacity="0.32" />
            <stop offset="100%" stop-color="var(--accent-main)" stop-opacity="0.02" />
          </linearGradient>
        </defs>

        <!-- Grid Lines -->
        {#each [
          { y: chartGeometry.y100, label: '100%' },
          { y: chartGeometry.y50, label: '50%' },
          { y: chartGeometry.y0, label: '0%' },
        ] as g}
          <line
            x1={PAD_L}
            y1={g.y}
            x2={CHART_W - PAD_R}
            y2={g.y}
            stroke="currentColor"
            class="text-border"
            stroke-width="1"
          />
          <text
            x={PAD_L - 5}
            y={g.y + 3}
            text-anchor="end"
            class="fill-ink-subtle font-mono text-[9.5px]"
          >
            {g.label}
          </text>
        {/each}

        <!-- Filled Area & Polyline -->
        {#if chartGeometry.areaPath}
          <path d={chartGeometry.areaPath} fill="url(#memAreaGrad)" />
          <polyline
            fill="none"
            stroke="var(--accent-main)"
            stroke-width="2"
            stroke-linejoin="round"
            stroke-linecap="round"
            points={chartGeometry.linePoints}
          />
        {/if}

        <!-- Threshold Dashed Line -->
        {#if cfg?.autoReleaseEnabled}
          <line
            x1={PAD_L}
            y1={chartGeometry.thrY}
            x2={CHART_W - PAD_R}
            y2={chartGeometry.thrY}
            stroke="var(--status-warn)"
            stroke-width="1.25"
            stroke-dasharray="5 4"
          />
          <text
            x={CHART_W - PAD_R - 2}
            y={Math.max(PAD_T + 9, chartGeometry.thrY - 3)}
            text-anchor="end"
            fill="var(--status-warn)"
            class="font-mono text-[9.5px] font-semibold"
          >
            自动释放 {displayThreshold}%
          </text>
        {/if}

        <!-- Release Event Markers -->
        {#each chartGeometry.releaseMarkers as m}
          <line
            x1={m.x}
            y1={PAD_T}
            x2={m.x}
            y2={chartGeometry.y0}
            stroke="var(--status-ok)"
            stroke-width="1"
            stroke-dasharray="2 3"
            opacity="0.65"
          />
          <circle
            cx={m.x}
            cy={m.y}
            r="3.5"
            fill="var(--status-ok)"
            stroke="var(--bg-panel)"
            stroke-width="1.2"
          />
        {/each}
      </svg>

      {#if cfg && !cfg.monitorEnabled}
        <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-dashed border-border bg-panel/60 px-3 py-2 text-[11.5px] text-ink-subtle">
          <span>当前未开启持续监控，仅展示进入页面时的单次采样。</span>
          <button
            type="button"
            disabled={savingCfg}
            onclick={() => void patchConfig({ monitorEnabled: true }, '已开启后台持续内存监控')}
            class="font-medium text-accent hover:underline cursor-pointer"
          >
            立即开启持续监控 →
          </button>
        </div>
      {/if}
    </div>

    <!-- Manual Action Row -->
    <div class="flex flex-wrap items-center justify-between gap-2 pt-0.5">
      <div class="flex flex-wrap items-center gap-2">
        <button
          type="button"
          onclick={() => void optimizeMemory('working_set')}
          disabled={memBusy}
          class="rounded-lg border border-border bg-surface px-3 py-1.5 text-[12px] font-medium text-ink hover:border-accent hover:text-accent disabled:opacity-50 cursor-pointer"
        >
          温和整理工作集（免 UAC）
        </button>
        <button
          type="button"
          onclick={() => void optimizeMemory('standby')}
          disabled={memBusy}
          class="rounded-lg border border-warn/40 bg-warn/10 px-3 py-1.5 text-[12px] font-medium text-warn hover:bg-warn hover:text-white disabled:opacity-50 cursor-pointer"
        >
          释放备用列表 (UAC)
        </button>
        <button
          type="button"
          onclick={() => void optimizeMemory('both')}
          disabled={memBusy}
          class="inline-flex items-center gap-1.5 rounded-lg bg-accent px-3.5 py-1.5 text-[12px] font-medium text-accent-ink hover:opacity-90 disabled:opacity-50 cursor-pointer"
        >
          <Activity size={13.5} />
          <span>立即深度释放</span>
        </button>
      </div>

      <button
        type="button"
        onclick={() => void Promise.all([loadGuard(), loadMemory()])}
        disabled={memLoading}
        class="inline-flex items-center gap-1.5 rounded-lg border border-border bg-surface px-2.5 py-1.5 text-[12px] text-ink-muted hover:text-ink cursor-pointer"
      >
        <RefreshCw size={13} class={memLoading ? 'animate-spin' : ''} />
        <span>刷新</span>
      </button>
    </div>
  </section>

  <!-- Desktop Floating Status Ball Quick Control -->
  <FloatBallCard {isSimple} compact />

  <!-- 2. Auto Threshold Deep Release Guard Rules -->
  {#if cfg}
    <section class="rounded-xl border border-border bg-panel p-4 space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="space-y-0.5">
          <div class="flex flex-wrap items-center gap-2">
            <ShieldCheck size={16} class="text-accent" />
            <h3 class="text-[14px] font-semibold text-ink">阈值自动深度释放守护</h3>
            {#if !cfg.autoReleaseEnabled}
              <span class="rounded-full bg-surface px-2 py-0.5 text-[10.5px] text-ink-subtle ring-1 ring-border">
                未开启
              </span>
            {:else if guard && guard.cooldownRemainingSecs > 0}
              <span class="inline-flex items-center gap-1 rounded-full bg-surface px-2 py-0.5 font-mono text-[10.5px] text-ink-muted ring-1 ring-border tabular-nums">
                <Clock size={10.5} />
                冷却中 · 剩余 {formatCountdown(guard.cooldownRemainingSecs)}
              </span>
            {:else if guard && guard.aboveThresholdSecs > 0}
              <span class="inline-flex items-center gap-1 rounded-full bg-warn/15 px-2 py-0.5 font-mono text-[10.5px] font-medium text-warn tabular-nums">
                连续超标 {guard.aboveThresholdSecs}s / {cfg.sustainSecs}s
              </span>
            {:else}
              <span class="rounded-full bg-ok/15 px-2 py-0.5 text-[10.5px] font-medium text-ok">
                守护待命中 (≥{cfg.thresholdPercent}%)
              </span>
            {/if}
          </div>
          <p class="text-[12px] text-ink-subtle">
            {isSimple
              ? '当物理内存持续超过设定百分比时自动触发释放，带防抖和冷却时间，防止频繁反复清理造成掉帧。'
              : '支持自定义触发阈值（50–95%）、持续超标防抖、释放后冷却防抖动及进程免整理白名单；自动释放绝不突然弹出 UAC 窗口。'}
          </p>
        </div>

        <button
          type="button"
          role="switch"
          aria-checked={cfg.autoReleaseEnabled}
          aria-label="开启或关闭阈值自动释放"
          disabled={savingCfg}
          onclick={() =>
            void patchConfig(
              {
                autoReleaseEnabled: !cfg.autoReleaseEnabled,
                monitorEnabled: !cfg.autoReleaseEnabled ? true : cfg.monitorEnabled,
              },
              !cfg.autoReleaseEnabled
                ? `已开启自动内存释放（≥${cfg.thresholdPercent}% 持续 ${cfg.sustainSecs}s 触发）`
                : '已关闭自动内存释放',
            )}
          class="relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors cursor-pointer disabled:opacity-50 {cfg.autoReleaseEnabled
            ? 'bg-accent'
            : 'bg-border-strong'}"
        >
          <span
            class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform {cfg.autoReleaseEnabled
              ? 'translate-x-5.5'
              : 'translate-x-0.5'}"
          ></span>
        </button>
      </div>

      {#if lowThresholdRisk}
        <div class="flex flex-wrap items-center justify-between gap-2.5 rounded-lg border border-warn/45 bg-warn/10 px-3.5 py-2.5 text-[12px]">
          <div class="flex min-w-0 flex-1 items-start gap-2">
            <AlertTriangle size={15} class="mt-0.5 shrink-0 text-warn" />
            <div class="space-y-0.5">
              <div class="font-semibold text-ink">
                防换页卡顿提醒：当前阈值（{cfg.thresholdPercent}%）偏低{commitRatio >= 1.35 ? ` · 已提交虚拟内存达物理 ${commitRatio.toFixed(1)}×` : ''}
              </div>
              <p class="text-[11.5px] text-ink-muted">
                日常占用接近阈值时，频繁执行工作集 + 备用列表深度释放会把活跃页挤进 Memory Compression 或硬盘页面文件，高负载编译时反而更容易引发缺页中断与鼠标微卡顿。建议调至 <strong>85%–90%</strong> 或改为仅清备用列表。
              </p>
            </div>
          </div>
          <div class="flex shrink-0 flex-wrap gap-1.5">
            {#if cfg.thresholdPercent < 85}
              <button
                type="button"
                disabled={savingCfg}
                onclick={() => void patchConfig({ thresholdPercent: 85 }, '已将自动释放阈值调至推荐 85%')}
                class="rounded-md bg-accent px-2.5 py-1 text-[11.5px] font-medium text-white hover:opacity-90 cursor-pointer"
              >
                调至推荐 85%
              </button>
            {/if}
            {#if cfg.releaseMode === 'both'}
              <button
                type="button"
                disabled={savingCfg}
                onclick={() => void patchConfig({ releaseMode: 'standby' }, '已切换为「仅清空备用列表」（不动活跃工作集）')}
                class="rounded-md border border-border bg-panel px-2.5 py-1 text-[11.5px] text-ink hover:border-accent cursor-pointer"
              >
                仅清备用列表
              </button>
            {/if}
          </div>
        </div>
      {/if}

      <!-- Privilege Status Bar (Honest UAC explanation for Standby List) -->
      {#if modeNeedsAdmin}
        {#if guard?.isSelfElevated}
          <div class="flex items-center gap-2 rounded-lg border border-ok/35 bg-ok/10 px-3 py-2 text-[11.5px] text-ink">
            <CheckCircle2 size={14.5} class="shrink-0 text-ok" />
            <span>
              当前 WinDeck <strong>已以管理员权限运行</strong>，到达阈值后可全程静默执行完整深度释放（工作集 + Standby List），无需弹窗。
            </span>
          </div>
        {:else if guard?.canSilentDeepRelease}
          <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-ok/35 bg-ok/10 px-3 py-2 text-[11.5px] text-ink">
            <div class="flex items-center gap-2">
              <CheckCircle2 size={14.5} class="shrink-0 text-ok" />
              <span>
                临时管理员授权窗已解锁（当前可静默清空备用列表）；若需长时间挂机自动深度释放，建议以管理员身份重启 WinDeck。
              </span>
            </div>
            <button
              type="button"
              disabled={elevRestartBusy}
              onclick={() => void relaunchAsAdmin()}
              class="inline-flex shrink-0 items-center gap-1 rounded-md border border-border bg-panel px-2.5 py-1 text-[11px] font-medium text-ink hover:border-accent hover:text-accent cursor-pointer"
            >
              <Shield size={11.5} />
              <span>以管理员重启</span>
            </button>
          </div>
        {:else}
          <div class="flex flex-wrap items-center justify-between gap-2.5 rounded-lg border border-warn/40 bg-warn/10 px-3.5 py-2.5 text-[11.5px]">
            <div class="flex items-start gap-2 text-ink">
              <AlertTriangle size={15} class="mt-0.5 shrink-0 text-warn" />
              <div class="space-y-0.5">
                <div>
                  <strong>权限提示：</strong>清空系统备用列表（<code class="font-mono">Standby List</code>）受 Windows 内核保护，必须具备管理员权限。为避免打游戏时突然弹 UAC 确认框，WinDeck <strong>不会</strong>在后台强行弹窗。
                </div>
                <div class="text-ink-muted">
                  {cfg.releaseMode === 'both' && cfg.fallbackToWorkingSet
                    ? '当前未提权时，到阈值将自动静默降级为「温和整理工作集」；点击右侧以管理员重启即可解锁全自动深度释放。'
                    : '点击右侧「以管理员重启 WinDeck」一次授权后，即可长期静默自动清空备用列表。'}
                </div>
              </div>
            </div>
            <button
              type="button"
              disabled={elevRestartBusy}
              onclick={() => void relaunchAsAdmin()}
              class="inline-flex shrink-0 items-center gap-1.5 rounded-lg bg-warn px-3 py-1.5 text-[11.5px] font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
            >
              <Shield size={12.5} />
              <span>{elevRestartBusy ? '正在重启…' : '以管理员身份重启'}</span>
            </button>
          </div>
        {/if}
      {/if}

      <!-- Threshold Slider & Presets -->
      <div class="space-y-2.5 border-t border-border pt-3.5">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <label for="mem-thr-slider" class="text-[12.5px] font-medium text-ink">
            触发阈值：物理内存占用 ≥ <span class="font-mono text-[14px] font-semibold text-accent tabular-nums">{displayThreshold}%</span>
            {#if totalBytes > 0}
              <span class="ml-1 font-mono text-[11px] font-normal text-ink-subtle tabular-nums">
                （约 {formatBytes(Math.round((totalBytes * displayThreshold) / 100))} / {formatBytes(totalBytes)}）
              </span>
            {/if}
          </label>
          <div class="flex flex-wrap gap-1">
            {#each thresholdPresets as p}
              <button
                type="button"
                disabled={savingCfg}
                onclick={() => {
                  thresholdDraft = p;
                  void patchConfig({ thresholdPercent: p });
                }}
                class="rounded-md px-2 py-0.5 font-mono text-[11.5px] font-medium cursor-pointer {displayThreshold === p
                  ? 'bg-accent text-accent-ink'
                  : 'bg-surface text-ink-muted ring-1 ring-border hover:text-ink'}"
              >
                {p}%
              </button>
            {/each}
          </div>
        </div>
        <input
          id="mem-thr-slider"
          type="range"
          min="50"
          max="95"
          step="1"
          bind:value={thresholdDraft}
          oninput={() => (draggingThreshold = true)}
          onchange={() => {
            draggingThreshold = false;
            void patchConfig({ thresholdPercent: thresholdDraft });
          }}
          class="w-full accent-accent cursor-pointer"
        />
        <div class="flex justify-between font-mono text-[10px] text-ink-subtle">
          <span>50%（较激进）</span>
          <span>80% – 85%（推荐日常）</span>
          <span>95%（仅吃紧时）</span>
        </div>
      </div>

      <!-- Release Mode Selector -->
      <div class="grid gap-2 sm:grid-cols-3 border-t border-border pt-3.5">
        {#each [
          {
            id: 'both',
            title: '深度释放（推荐）',
            badge: '工作集 + 备用列表',
            desc: '同时回收进程闲置页并清空系统文件缓存，降幅最明显（清空备用列表需管理员）。',
          },
          {
            id: 'working_set',
            title: '温和整理工作集',
            badge: '免 UAC',
            desc: '仅把各软件暂不活跃的内存页移出工作集，无需管理员权限，随时可静默执行。',
          },
          {
            id: 'standby',
            title: '仅清空备用列表',
            badge: '需管理员',
            desc: '不动软件活跃工作集，仅释放 Windows 文件预读缓存，对切换软件卡顿影响最小。',
          },
        ] as m}
          <button
            type="button"
            disabled={savingCfg}
            onclick={() => void patchConfig({ releaseMode: m.id })}
            class="rounded-xl border p-3 text-left transition-colors cursor-pointer {cfg.releaseMode === m.id
              ? 'border-accent bg-accent-soft/60 ring-1 ring-accent/25'
              : 'border-border bg-panel-alt hover:border-border-strong'}"
          >
            <div class="flex items-center justify-between gap-1.5">
              <span class="text-[12.5px] font-semibold text-ink">{m.title}</span>
              <span class="rounded bg-surface px-1.5 py-0.5 text-[10px] text-ink-subtle ring-1 ring-border">
                {m.badge}
              </span>
            </div>
            <p class="mt-1 text-[11px] leading-relaxed text-ink-subtle">{m.desc}</p>
          </button>
        {/each}
      </div>

      <!-- Debounce & Cooldown -->
      <div class="grid gap-3 border-t border-border pt-3.5 sm:grid-cols-2 text-[12px]">
        <div class="space-y-1.5">
          <div class="font-medium text-ink">连续超标多久后触发（防瞬时抖动）</div>
          <div class="flex flex-wrap gap-1.5">
            {#each sustainChoices as c}
              <button
                type="button"
                disabled={savingCfg}
                onclick={() => void patchConfig({ sustainSecs: c.secs })}
                class="rounded-md px-2 py-1 text-[11.5px] cursor-pointer {cfg.sustainSecs === c.secs
                  ? 'bg-accent text-accent-ink font-medium'
                  : 'bg-surface text-ink-muted ring-1 ring-border hover:text-ink'}"
              >
                {c.label}
              </button>
            {/each}
          </div>
        </div>
        <div class="space-y-1.5">
          <div class="font-medium text-ink">释放后冷却时长（防频繁狂清）</div>
          <div class="flex flex-wrap gap-1.5">
            {#each cooldownChoices as c}
              <button
                type="button"
                disabled={savingCfg}
                onclick={() => void patchConfig({ cooldownSecs: c.secs })}
                class="rounded-md px-2 py-1 text-[11.5px] cursor-pointer {cfg.cooldownSecs === c.secs
                  ? 'bg-accent text-accent-ink font-medium'
                  : 'bg-surface text-ink-muted ring-1 ring-border hover:text-ink'}"
              >
                {c.label}
              </button>
            {/each}
          </div>
        </div>
      </div>

      <!-- Display & Fallback Options -->
      <div class="flex flex-wrap items-center gap-x-5 gap-y-2 border-t border-border pt-3 text-[12px] text-ink-muted">
        <label class="inline-flex items-center gap-1.5 cursor-pointer select-none">
          <input
            type="checkbox"
            checked={cfg.showTrayPercent}
            onchange={(e) => void patchConfig({ showTrayPercent: e.currentTarget.checked })}
            class="h-3.5 w-3.5 accent-accent cursor-pointer"
          />
          <span>托盘悬停显示实时内存</span>
        </label>
        <label class="inline-flex items-center gap-1.5 cursor-pointer select-none">
          <input
            type="checkbox"
            checked={cfg.showTopbarPill}
            onchange={(e) => void patchConfig({ showTopbarPill: e.currentTarget.checked })}
            class="h-3.5 w-3.5 accent-accent cursor-pointer"
          />
          <span>窗口顶栏显示实时内存胶囊</span>
        </label>
        {#if cfg.releaseMode === 'both'}
          <label class="inline-flex items-center gap-1.5 cursor-pointer select-none">
            <input
              type="checkbox"
              checked={cfg.fallbackToWorkingSet}
              onchange={(e) => void patchConfig({ fallbackToWorkingSet: e.currentTarget.checked })}
              class="h-3.5 w-3.5 accent-accent cursor-pointer"
            />
            <span>无管理员权限时自动降级为温和整理（不弹 UAC）</span>
          </label>
        {/if}
      </div>

      <!-- Process Whitelist (Skip Working-Set Trim) -->
      <div class="space-y-2 border-t border-border pt-3">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="text-[12px] font-medium text-ink">
            免整理进程白名单
            <span class="ml-1 text-[11px] font-normal text-ink-subtle">
              （保护正在玩的游戏、直播或本地模型进程，整理工作集时自动跳过；也可在下方列表一键点「保护」）
            </span>
          </div>
        </div>
        <div class="flex flex-wrap items-center gap-1.5">
          {#each cfg.excludeProcesses as proc (proc)}
            <span class="inline-flex items-center gap-1 rounded-full bg-accent-soft px-2.5 py-0.5 font-mono text-[11px] font-medium text-accent">
              <span>{proc}</span>
              <button
                type="button"
                onclick={() => void toggleExcludeProcess(proc)}
                aria-label={`移除 ${proc}`}
                class="rounded-full p-0.5 hover:bg-accent/20 cursor-pointer"
              >
                <X size={10.5} />
              </button>
            </span>
          {/each}
          <form
            class="inline-flex items-center gap-1"
            onsubmit={(e) => {
              e.preventDefault();
              void addExcludeFromInput();
            }}
          >
            <input
              bind:value={excludeDraft}
              type="text"
              placeholder="如 cs2.exe, ollama.exe"
              class="w-44 rounded-lg border border-border bg-surface px-2.5 py-1 font-mono text-[11.5px] text-ink outline-none focus:border-accent"
            />
            <button
              type="submit"
              disabled={!excludeDraft.trim() || savingCfg}
              class="inline-flex items-center gap-1 rounded-lg border border-border bg-surface px-2 py-1 text-[11.5px] text-ink hover:border-accent hover:text-accent disabled:opacity-40 cursor-pointer"
            >
              <Plus size={12} />
              <span>添加</span>
            </button>
          </form>
        </div>
      </div>
    </section>
  {/if}

  <!-- 3. Collapsible Deep Release Principle Explanation -->
  <section class="overflow-hidden rounded-xl border border-border bg-panel">
    <button
      type="button"
      onclick={() => (showPrinciple = !showPrinciple)}
      class="flex w-full items-center justify-between px-4 py-3 text-left transition-colors hover:bg-panel-alt cursor-pointer"
    >
      <div class="flex items-center gap-2 text-[13px] font-semibold text-ink">
        <BookOpen size={15} class="text-accent" />
        <span>「深度释放」是怎么工作的？会丢数据或伤硬件吗？</span>
      </div>
      <span class="inline-flex items-center gap-1 text-[11.5px] text-ink-subtle">
        <span>{showPrinciple ? '收起' : '展开了解'}</span>
        {#if showPrinciple}
          <ChevronDown size={14} />
        {:else}
          <ChevronRight size={14} />
        {/if}
      </span>
    </button>

    {#if showPrinciple}
      <div class="space-y-3 border-t border-border bg-surface/50 px-4 py-3.5 text-[12px] leading-relaxed text-ink-muted">
        <!-- 4-Stage Visual Bar -->
        <div class="grid gap-2 sm:grid-cols-4 text-[11px]">
          <div class="rounded-lg border border-accent/35 bg-accent-soft/45 p-2.5">
            <div class="font-semibold text-ink">1. 活跃工作集 (Active)</div>
            <div class="mt-0.5 text-ink-subtle">软件当前直接映射在内存里的代码与数据页。</div>
          </div>
          <div class="rounded-lg border border-warn/35 bg-warn/10 p-2.5">
            <div class="font-semibold text-ink">2. 已修改页 (Modified)</div>
            <div class="mt-0.5 text-ink-subtle">改过但尚未写回硬盘/页面文件的“脏页”。</div>
          </div>
          <div class="rounded-lg border border-border bg-panel p-2.5">
            <div class="font-semibold text-ink">3. 备用列表 (Standby)</div>
            <div class="mt-0.5 text-ink-subtle">已关闭软件/预读文件的干净缓存，再次打开可秒读。</div>
          </div>
          <div class="rounded-lg border border-ok/35 bg-ok/10 p-2.5">
            <div class="font-semibold text-ink">4. 空闲/零页 (Free)</div>
            <div class="mt-0.5 text-ink-subtle">完全空出来的物理内存，新程序可直接拿去用。</div>
          </div>
        </div>

        <div class="space-y-1.5">
          <p>
            <strong class="text-ink">第一步 · 温和整理工作集</strong>
            {#if !isSimple}<code class="mx-1 rounded bg-panel px-1 py-0.5 font-mono text-[11px] ring-1 ring-border">psapi!EmptyWorkingSet</code>{/if}：
            遍历非受保护、非白名单的用户进程，请 Windows 内存管理器把进程当前暂时没用到的页面移出工作集——其中<strong>干净页</strong>进入「备用列表」，<strong>已修改页</strong>标为待写回「已修改列表」（需要时由系统写到 <code class="font-mono">pagefile.sys</code>）。它<strong>不会强杀进程、也不会丢失任何未保存文档</strong>。
          </p>
          <p>
            <strong class="text-ink">第二步 · 清空系统备用列表</strong>
            {#if !isSimple}<code class="mx-1 rounded bg-panel px-1 py-0.5 font-mono text-[11px] ring-1 ring-border">ntdll!NtSetSystemInformation(80, MemoryPurgeStandbyList=4)</code> + <code class="rounded bg-panel px-1 py-0.5 font-mono text-[11px] ring-1 ring-border">SeProfileSingleProcessPrivilege</code>{/if}：
            把「备用列表」里的干净缓存页（包括第一步刚移出来的页以及 Windows SuperFetch/文件缓存）一次性移到「空闲页」，让可用物理内存立刻腾出来。
          </p>
          <p>
            <strong class="text-ink">深度释放 = 第一步 + 第二步</strong>，与微软 Sysinternals <code class="font-mono">RAMMap</code> 的清理原理一致（不写入内核驱动、不修改注册表）。
          </p>
          <p class="rounded-lg border border-warn/30 bg-warn/10 px-3 py-2 text-[11.5px] text-ink">
            <strong>真实副作用提示（不吹嘘）：</strong>不会损坏内存条或丢数据，但刚释放后的几秒内，如果立刻切回后台大软件或重载素材，因为缓存被清空，系统需要重新从 SSD 读回（软/硬缺页），可能出现<strong>短暂轻微卡顿</strong>，并且几分钟后活跃进程会自然重新把常用页加载回内存。所以推荐把阈值设在 <strong>80%–85%</strong>、搭配 <strong>6 秒防抖 + 3 分钟以上冷却</strong>，并把正在玩的游戏加入上方白名单。
          </p>
        </div>
      </div>
    {/if}
  </section>

  <!-- 4. Auto-Release History Log -->
  {#if events.length > 0}
    <section class="overflow-hidden rounded-xl border border-border bg-panel">
      <div class="flex items-center justify-between border-b border-border bg-panel-alt px-4 py-2.5">
        <div class="flex items-center gap-2 text-[12.5px] font-semibold text-ink">
          <span>自动释放记录（最近 {events.length} 条）</span>
          {#if guard && guard.totalAutoReleases > 0}
            <span class="font-mono text-[11px] font-normal text-ink-subtle tabular-nums">
              · 累计回落 {formatBytes(guard.totalFreedBytes)}
            </span>
          {/if}
        </div>
        <button
          type="button"
          onclick={() => void clearEvents()}
          class="inline-flex items-center gap-1 rounded px-2 py-0.5 text-[11px] text-ink-subtle hover:bg-surface hover:text-danger cursor-pointer"
        >
          <Trash2 size={11.5} />
          <span>清空</span>
        </button>
      </div>
      <div class="max-h-52 divide-y divide-border overflow-y-auto text-[11.5px]">
        {#each events as ev (ev.id)}
          <div class="flex flex-wrap items-center justify-between gap-2 px-4 py-2 hover:bg-surface/50">
            <div class="min-w-0 flex-1 space-y-0.5">
              <div class="flex flex-wrap items-center gap-1.5">
                <span class="font-mono text-[11px] text-ink-subtle tabular-nums">{ev.timestamp}</span>
                <span
                  class="rounded px-1.5 py-0.5 text-[10px] font-medium {ev.actualMode === 'skipped'
                    ? 'bg-warn/15 text-warn'
                    : ev.actualMode === 'both'
                      ? 'bg-accent-soft text-accent'
                      : 'bg-ok/15 text-ok'}"
                >
                  {modeBadgeLabel(ev.actualMode)}
                </span>
                <span class="font-mono font-semibold tabular-nums text-ink">
                  {ev.triggerLoadPercent}% → {ev.afterLoadPercent}%
                </span>
                {#if ev.freedBytes > 0}
                  <span class="font-mono text-ok tabular-nums">-{formatBytes(ev.freedBytes)}</span>
                {/if}
              </div>
              <div class="truncate text-ink-muted" title={ev.note}>{ev.note}</div>
            </div>
          </div>
        {/each}
      </div>
    </section>
  {/if}

  <!-- 5. Top 40 Processes Table -->
  <section class="rounded-xl border border-border bg-panel p-4 space-y-3">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div class="flex items-center gap-2">
        <h4 class="text-[13px] font-semibold text-ink">内存占用 Top 40 进程</h4>
        {#if cfg?.monitorEnabled}
          <span class="text-[11px] text-ink-subtle">（每 4 秒自动刷新）</span>
        {/if}
      </div>
      <input
        bind:value={memQuery}
        type="text"
        placeholder="筛选进程名或 PID…"
        class="w-48 rounded-lg border border-border bg-surface px-3 py-1 text-[12px] text-ink outline-none focus:border-accent"
      />
    </div>

    {#if memSnap}
      <div class="max-h-96 overflow-y-auto divide-y divide-border rounded-lg border border-border">
        {#each filteredMemProcs as p (p.pid)}
          {@const protectedByUser = isExcludedProcess(p.name)}
          <div class="perf-row flex items-center justify-between gap-3 px-3.5 py-2 hover:bg-surface/60">
            <div class="min-w-0 flex-1">
              <div class="flex items-center gap-2 text-[12.5px]">
                <span class="truncate font-medium text-ink">{p.name}</span>
                {#if !isSimple}
                  <code class="font-mono text-[11px] text-ink-subtle">PID {p.pid}</code>
                {/if}
                {#if p.isProtected}
                  <span class="rounded bg-surface px-1.5 py-0.5 text-[10px] text-ink-subtle ring-1 ring-border">
                    系统
                  </span>
                {:else if protectedByUser}
                  <span class="rounded bg-accent-soft px-1.5 py-0.5 text-[10px] font-medium text-accent">
                    免整理
                  </span>
                {/if}
              </div>
              {#if !isSimple && p.exePath}
                <div class="truncate font-mono text-[10.5px] text-ink-subtle">{p.exePath}</div>
              {/if}
            </div>
            <div class="flex shrink-0 items-center gap-2.5">
              <div class="text-right font-mono tabular-nums">
                <div class="text-[12.5px] font-semibold text-ink">{formatBytes(p.workingSetBytes)}</div>
                <div class="text-[10.5px] text-ink-subtle">{p.sharePercent.toFixed(1)}%</div>
              </div>
              {#if !p.isProtected}
                <button
                  type="button"
                  disabled={savingCfg}
                  onclick={() => void toggleExcludeProcess(p.name)}
                  title={protectedByUser ? '取消免整理保护' : '加入免整理白名单（整理工作集时跳过该进程）'}
                  class="rounded border px-2 py-0.5 text-[11px] cursor-pointer {protectedByUser
                    ? 'border-accent/45 bg-accent-soft text-accent'
                    : 'border-border bg-surface text-ink-muted hover:border-accent hover:text-accent'}"
                >
                  {protectedByUser ? '已保护' : '保护'}
                </button>
                <button
                  type="button"
                  onclick={async () => {
                    try {
                      const res = await api.executeAction('toolbox.file_lock.kill', {
                        pid: p.pid,
                        processName: p.name,
                      });
                      appStore.pushToast('ok', res.message);
                      void loadMemory(true);
                    } catch (err) {
                      appStore.pushToast('error', formatApiError(err));
                    }
                  }}
                  class="rounded border border-danger/35 bg-danger/10 px-2 py-0.5 text-[11px] text-danger hover:bg-danger hover:text-white cursor-pointer"
                >
                  结束
                </button>
              {/if}
            </div>
          </div>
        {/each}
      </div>
    {:else}
      <div class="py-10 text-center text-[13px] text-ink-subtle">正在读取内存进程快照…</div>
    {/if}
  </section>
</div>
