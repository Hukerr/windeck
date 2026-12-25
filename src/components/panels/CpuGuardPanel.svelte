<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import {
    Activity,
    AlertTriangle,
    BookOpen,
    CheckCircle2,
    ChevronDown,
    ChevronRight,
    Cpu,
    Gauge,
    MousePointer,
    Plus,
    RefreshCw,
    RotateCcw,
    Shield,
    ShieldAlert,
    ShieldCheck,
    Terminal,
    Trash2,
    X,
    Zap,
  } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { formatBytes } from '../../lib/format';
  import { appStore } from '../../lib/stores/app.svelte';
  import type {
    CargoJobsStatus,
    CpuGuardConfig,
    CpuGuardEvent,
    CpuGuardStatus,
    CpuGuardTick,
    CpuSamplePoint,
    StutterDiagnosisSnapshot,
  } from '../../lib/types';

  let { isSimple }: { isSimple: boolean } = $props();

  const MAX_CHART_POINTS = 120;
  const CHART_W = 640;
  const CHART_H = 140;
  const PAD_L = 34;
  const PAD_R = 12;
  const PAD_T = 10;
  const PAD_B = 18;

  const SUGGESTED_RULES = [
    'rustc.exe',
    'cargo.exe',
    'link.exe',
    'lld-link.exe',
    'cl.exe',
    'msbuild.exe',
    'clang.exe',
    'ffmpeg.exe',
    '7z.exe',
    'makensis.exe',
  ];

  let status = $state<CpuGuardStatus | null>(null);
  let samples = $state<CpuSamplePoint[]>([]);
  let events = $state<CpuGuardEvent[]>([]);
  let saving = $state(false);
  let releasing = $state(false);
  let elevBusy = $state(false);

  // Slider draft
  let triggerDraft = $state(80);
  let draggingTrigger = false;

  // Lists
  let ruleDraft = $state('');
  let wlDraft = $state('');
  let showWhitelist = $state(false);
  let showBoundary = $state(false);

  // Stutter diagnosis
  let diag = $state<StutterDiagnosisSnapshot | null>(null);
  let diagLoading = $state(false);
  let sortBy = $state<'cpu' | 'commit' | 'ws' | 'io'>('cpu');
  let procQuery = $state('');

  // Cargo jobs helper
  let cargoSt = $state<CargoJobsStatus | null>(null);
  let cargoBusy = $state(false);
  let cargoDraft = $state<number>(18);

  let unlistenTick: UnlistenFn | null = null;
  let unlistenCfg: UnlistenFn | null = null;

  let cfg = $derived(status?.config ?? null);
  let cores = $derived(status?.logicalCores ?? diag?.logicalCores ?? 4);
  let liveCpu = $derived(status?.current.cpuPercent ?? Math.round(diag?.totalCpuPercent ?? 0));
  let displayTrigger = $derived(draggingTrigger ? triggerDraft : (cfg?.triggerCpuPercent ?? 80));
  let commitRatioPct = $derived(
    status?.current.commitRatioPct ?? Math.round((diag?.commitRatioToPhys ?? 0) * 100),
  );

  let reserveChoices = $derived.by(() => {
    const maxRes = Math.max(0, cores - 2);
    const rec = status?.recommendedReserveCores ?? 0;
    const raw = [0, 1, 2, 3, 4, 6, 8].filter((n) => n <= maxRes);
    if (rec > 0 && !raw.includes(rec) && rec <= maxRes) raw.push(rec);
    raw.sort((a, b) => a - b);
    // Keep compact preset set
    return raw.filter((n) => n === 0 || n === rec || [2, 4, 6, 8].includes(n) || cores <= 8);
  });

  let cargoPresets = $derived.by(() => {
    const c = cargoSt?.logicalCores ?? cores;
    const rec = cargoSt?.recommendedJobs ?? Math.max(1, c - 2);
    const list = [
      Math.max(1, rec - 4),
      Math.max(1, rec - 2),
      rec,
      Math.max(1, c - 2),
    ].filter((n, i, arr) => n >= 1 && n < c && arr.indexOf(n) === i);
    list.sort((a, b) => a - b);
    return list;
  });

  let sortedGroups = $derived.by(() => {
    const list = [...(diag?.groupedProcesses ?? [])];
    const q = procQuery.trim().toLowerCase();
    const filtered = q ? list.filter((g) => g.name.toLowerCase().includes(q)) : list;
    filtered.sort((a, b) => {
      if (sortBy === 'commit') return b.commitBytes - a.commitBytes;
      if (sortBy === 'ws') return b.workingSetBytes - a.workingSetBytes;
      if (sortBy === 'io') return b.ioBytesPerSec - a.ioBytesPerSec;
      return b.cpuPercent - a.cpuPercent || b.commitBytes - a.commitBytes;
    });
    return filtered;
  });

  let cpuToneText = $derived.by(() => {
    if (status?.engaged || liveCpu >= displayTrigger) return 'text-danger';
    if (liveCpu >= Math.max(55, displayTrigger - 15)) return 'text-warn';
    return 'text-ok';
  });

  let cpuBarColor = $derived.by(() => {
    if (status?.engaged || liveCpu >= displayTrigger) return 'bg-danger';
    if (liveCpu >= Math.max(55, displayTrigger - 15)) return 'bg-warn';
    return 'bg-ok';
  });

  let chartGeometry = $derived.by(() => {
    const innerW = CHART_W - PAD_L - PAD_R;
    const innerH = CHART_H - PAD_T - PAD_B;
    const pts = samples.length > 0 ? samples : status?.current ? [status.current] : [];
    const n = pts.length;
    const yOf = (pct: number) => {
      const clamped = Math.max(0, Math.min(100, pct));
      return PAD_T + innerH * (1 - clamped / 100);
    };
    const coords = pts.map((p, idx) => {
      const x = n <= 1 ? PAD_L + innerW : PAD_L + (innerW * idx) / (n - 1);
      return { x, y: yOf(p.cpuPercent), engaged: p.engaged, pct: p.cpuPercent };
    });
    const linePath =
      coords.length >= 2
        ? coords.map((c, i) => `${i === 0 ? 'M' : 'L'} ${c.x.toFixed(1)} ${c.y.toFixed(1)}`).join(' ')
        : coords.length === 1
          ? `M ${PAD_L} ${coords[0].y.toFixed(1)} L ${(PAD_L + innerW).toFixed(1)} ${coords[0].y.toFixed(1)}`
          : '';
    const baseY = PAD_T + innerH;
    const areaPath =
      coords.length >= 2
        ? `${linePath} L ${coords[coords.length - 1].x.toFixed(1)} ${baseY.toFixed(1)} L ${coords[0].x.toFixed(1)} ${baseY.toFixed(1)} Z`
        : coords.length === 1
          ? `M ${PAD_L} ${coords[0].y.toFixed(1)} L ${(PAD_L + innerW).toFixed(1)} ${coords[0].y.toFixed(1)} L ${(PAD_L + innerW).toFixed(1)} ${baseY.toFixed(1)} L ${PAD_L} ${baseY.toFixed(1)} Z`
          : '';
    return {
      linePath,
      areaPath,
      y0: yOf(0),
      y50: yOf(50),
      y100: yOf(100),
      yTrig: yOf(displayTrigger),
      yRel: yOf(cfg?.releaseCpuPercent ?? 60),
      engagedDots: coords.filter((c) => c.engaged),
      last: coords[coords.length - 1] ?? null,
      count: n,
    };
  });

  function formatRate(bps: number): string {
    if (bps <= 0) return '—';
    return `${formatBytes(bps)}/s`;
  }

  function modeLabel(mode: string): string {
    if (mode === 'idle') return '低优先级 + EcoQoS';
    if (mode === 'ecoqos') return '低于正常 + EcoQoS';
    return '低于正常优先级';
  }

  async function loadStatus() {
    if (!appStore.inTauri) return;
    try {
      const st = await api.getCpuGuardStatus();
      status = st;
      samples = st.samples ?? [];
      events = st.events ?? [];
      if (!draggingTrigger) triggerDraft = st.config.triggerCpuPercent;
      appStore.cpuCfg = st.config;
    } catch (err) {
      appStore.pushToast('error', `读取 CPU 防卡顿状态失败：${formatApiError(err)}`);
    }
  }

  async function loadCargo() {
    if (!appStore.inTauri) return;
    try {
      const c = await api.getCargoJobsStatus();
      cargoSt = c;
      cargoDraft = c.currentJobs ?? c.recommendedJobs;
    } catch {
      // ignore
    }
  }

  async function runDiagnosis() {
    if (!appStore.inTauri || diagLoading) return;
    diagLoading = true;
    try {
      diag = await api.diagnoseStutterNow(450);
    } catch (err) {
      appStore.pushToast('error', `卡顿诊断失败：${formatApiError(err)}`);
    } finally {
      diagLoading = false;
    }
  }

  async function savePatch(patch: Partial<CpuGuardConfig>, toastMsg?: string) {
    if (!cfg || !appStore.inTauri) return;
    saving = true;
    try {
      const next: CpuGuardConfig = { ...cfg, ...patch };
      // Keep hysteresis release band cleanly below trigger when trigger changes.
      if (patch.triggerCpuPercent !== undefined && patch.releaseCpuPercent === undefined) {
        next.releaseCpuPercent = Math.max(30, patch.triggerCpuPercent - 20);
      }
      const res = await api.saveCpuGuardConfig(next);
      status = res;
      samples = res.samples ?? samples;
      events = res.events ?? events;
      triggerDraft = res.config.triggerCpuPercent;
      appStore.cpuCfg = res.config;
      if (toastMsg) appStore.pushToast('ok', toastMsg);
    } catch (err) {
      appStore.pushToast('error', `保存配置失败：${formatApiError(err)}`);
    } finally {
      saving = false;
    }
  }

  async function releaseAll() {
    if (!appStore.inTauri || releasing) return;
    releasing = true;
    try {
      const n = await api.releaseCpuGuardNow();
      appStore.pushToast('ok', n > 0 ? `已立即恢复 ${n} 个进程原始优先级与核心亲和性` : '当前没有被限流的进程');
      await loadStatus();
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      releasing = false;
    }
  }

  async function clearEvents() {
    if (!appStore.inTauri) return;
    try {
      await api.clearCpuGuardEvents();
      events = [];
      appStore.pushToast('info', '已清空防卡顿介入日志');
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    }
  }

  function normalizeExe(raw: string): string {
    const s = raw.trim().toLowerCase();
    if (!s) return '';
    return s.endsWith('.exe') ? s : `${s}.exe`;
  }

  async function toggleRule(name: string) {
    if (!cfg) return;
    const item = name.trim().toLowerCase();
    if (!item) return;
    const exists = cfg.alwaysThrottleRules.includes(item);
    const nextRules = exists
      ? cfg.alwaysThrottleRules.filter((x) => x !== item)
      : [...cfg.alwaysThrottleRules, item];
    const nextWl = exists ? cfg.whitelist : cfg.whitelist.filter((x) => x !== item);
    await savePatch(
      { alwaysThrottleRules: nextRules, whitelist: nextWl },
      exists ? `已从常驻限流规则移除 ${item}` : `已将 ${item} 加入常驻限流规则`,
    );
    if (diag) {
      diag = {
        ...diag,
        groupedProcesses: diag.groupedProcesses.map((g) =>
          g.name.toLowerCase() === item
            ? { ...g, isRuleTarget: !exists, isWhitelisted: exists ? g.isWhitelisted : false }
            : g,
        ),
      };
    }
  }

  async function addRuleDraft() {
    const item = normalizeExe(ruleDraft);
    if (!item || !cfg) return;
    if (cfg.alwaysThrottleRules.includes(item)) {
      ruleDraft = '';
      return;
    }
    await toggleRule(item);
    ruleDraft = '';
  }

  async function toggleWhitelist(name: string) {
    if (!cfg) return;
    const item = name.trim().toLowerCase();
    if (!item) return;
    const exists = cfg.whitelist.includes(item);
    const nextWl = exists
      ? cfg.whitelist.filter((x) => x !== item)
      : [...cfg.whitelist, item];
    const nextRules = exists
      ? cfg.alwaysThrottleRules
      : cfg.alwaysThrottleRules.filter((x) => x !== item);
    await savePatch(
      { whitelist: nextWl, alwaysThrottleRules: nextRules },
      exists ? `已从免降权白名单移除 ${item}` : `已将 ${item} 加入免降权白名单`,
    );
    if (diag) {
      diag = {
        ...diag,
        groupedProcesses: diag.groupedProcesses.map((g) =>
          g.name.toLowerCase() === item
            ? { ...g, isWhitelisted: !exists, isRuleTarget: exists ? g.isRuleTarget : false }
            : g,
        ),
        hookSuspects: diag.hookSuspects.map((h) =>
          h.name.toLowerCase() === item ? { ...h, whitelisted: !exists } : h,
        ),
      };
    }
  }

  async function addWlDraft() {
    const item = normalizeExe(wlDraft);
    if (!item || !cfg) return;
    if (cfg.whitelist.includes(item)) {
      wlDraft = '';
      return;
    }
    await toggleWhitelist(item);
    wlDraft = '';
  }

  async function saveCargoJobs(jobs: number | null) {
    if (!appStore.inTauri || cargoBusy) return;
    cargoBusy = true;
    try {
      const res = await api.executeAction('power.cargo.jobs.save', { jobs });
      appStore.pushToast('ok', res.message);
      await Promise.all([loadCargo(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      cargoBusy = false;
    }
  }

  async function restartAdmin() {
    if (!appStore.inTauri || elevBusy) return;
    elevBusy = true;
    try {
      const msg = await api.restartAsAdmin('hardware:cpu');
      appStore.pushToast('ok', msg);
    } catch (err) {
      elevBusy = false;
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  function handleFindingAction(target: string | null) {
    if (!target) return;
    if (target === 'enable_cpu_guard') {
      void savePatch({ enabled: true }, '智能 CPU 防卡顿守护已开启');
    } else if (target === 'sort:commit') {
      sortBy = 'commit';
    } else if (target.startsWith('nav:')) {
      appStore.applyDeepLink(target.slice(4));
    }
  }

  onMount(() => {
    if (!appStore.inTauri) return;
    void loadStatus();
    void loadCargo();
    void runDiagnosis();
    void listen<CpuGuardTick>('windeck://cpu-tick', (event) => {
      const tk = event.payload;
      if (!tk || !status) return;
      status = {
        ...status,
        running: tk.running,
        engaged: tk.engaged,
        aboveSustainSecs: tk.aboveSustainSecs,
        activeThrottledPids: tk.activeThrottledPids,
        skippedElevatedPids: tk.skippedElevatedPids,
        activeGroups: tk.activeGroups,
        totalInterventions: tk.totalInterventions,
        current: tk.current,
      };
      samples = [...samples, tk.current].slice(-MAX_CHART_POINTS);
      if (tk.newEvent && !events.some((e) => e.id === tk.newEvent!.id)) {
        events = [tk.newEvent, ...events].slice(0, 25);
      }
    }).then((fn) => (unlistenTick = fn));
    void listen<CpuGuardConfig>('windeck://cpu-config', (event) => {
      if (event.payload && status) {
        status = { ...status, config: event.payload, running: event.payload.enabled };
        if (!draggingTrigger) triggerDraft = event.payload.triggerCpuPercent;
      }
    }).then((fn) => (unlistenCfg = fn));
  });

  onDestroy(() => {
    unlistenTick?.();
    unlistenCfg?.();
  });
</script>

<div class="space-y-4">
  <!-- 1. Continuous Smart CPU Anti-Stutter Guard (ProBalance + Core Reservation) -->
  <section class="rounded-xl border border-border bg-panel p-4 space-y-4">
    <div class="flex flex-wrap items-start justify-between gap-3">
      <div class="space-y-1 min-w-0 flex-1">
        <div class="flex flex-wrap items-center gap-2">
          <Zap size={16} class={status?.engaged ? 'text-danger' : status?.running ? 'text-ok' : 'text-accent'} />
          <h3 class="text-[14.5px] font-semibold text-ink">
            {isSimple ? '智能 CPU 防卡顿守护（自动留核）' : '智能 CPU 防卡顿守护（ProBalance + 亲和性留核）'}
          </h3>
          {#if status?.engaged}
            <span class="rounded-full bg-danger/15 px-2 py-0.5 text-[10.5px] font-medium text-danger">
              介入保护中 · 限流 {status.activeThrottledPids} 个进程
            </span>
          {:else if status?.running}
            <span class="rounded-full bg-ok/15 px-2 py-0.5 text-[10.5px] font-medium text-ok">
              守护中{status.activeThrottledPids > 0 ? ` · 规则接管 ${status.activeThrottledPids} 个` : ' · 低载待命'}
            </span>
          {:else}
            <span class="rounded-full bg-surface px-2 py-0.5 text-[10.5px] text-ink-subtle ring-1 ring-border">
              已关闭（零后台唤醒）
            </span>
          {/if}
          {#if status?.isSelfElevated}
            <span class="rounded-full bg-ok/10 px-2 py-0.5 text-[10px] text-ok">管理员态</span>
          {/if}
        </div>
        <p class="text-[12px] leading-relaxed text-ink-subtle">
          纯 Rust 后台常驻（关窗口进托盘仍持续保护）。平时 CPU 低载时仅做微秒级采样；当编译、转码等后台进程群把 CPU 冲高时，按进程名分组自动降权并预留前 {cfg?.reserveCores ?? 4} 个核心给桌面与鼠标，回落后自动还原。
        </p>
      </div>

      <div class="flex shrink-0 items-center gap-2">
        {#if status && status.activeThrottledPids > 0}
          <button
            type="button"
            onclick={() => void releaseAll()}
            disabled={releasing}
            class="flex items-center gap-1 rounded-lg border border-warn/45 bg-warn/10 px-2.5 py-1.5 text-[12px] font-medium text-warn hover:bg-warn/15 cursor-pointer"
          >
            <RotateCcw size={12.5} />
            <span>立即全部恢复</span>
          </button>
        {/if}
        <button
          type="button"
          role="switch"
          aria-checked={cfg?.enabled ?? false}
          aria-label="开关智能 CPU 防卡顿守护"
          disabled={!appStore.inTauri || saving || !cfg}
          onclick={() => cfg && void savePatch({ enabled: !cfg.enabled }, !cfg.enabled ? '智能 CPU 防卡顿守护已开启' : 'CPU 防卡顿守护已关闭，已恢复所有受控进程')}
          class="relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors disabled:opacity-45 cursor-pointer {cfg?.enabled ? 'bg-ok' : 'bg-border-strong'}"
        >
          <span
            class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform {cfg?.enabled ? 'translate-x-5.5' : 'translate-x-0.5'}"
          ></span>
        </button>
      </div>
    </div>

    {#if status && !status.isSelfElevated}
      <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-warn/35 bg-warn/10 px-3 py-2 text-[11.5px] text-ink-muted">
        <span class="flex items-center gap-1.5">
          <ShieldAlert size={13.5} class="shrink-0 text-warn" />
          当前为普通权限：可接管你启动的普通程序；若需接管管理员权限运行的编译器/工具，请以管理员重启（绝不静默弹 UAC）。
        </span>
        <button
          type="button"
          onclick={() => void restartAdmin()}
          disabled={elevBusy}
          class="shrink-0 rounded-md border border-warn/40 bg-panel px-2.5 py-1 text-[11px] font-medium text-ink hover:border-accent cursor-pointer"
        >
          {elevBusy ? '正在重启…' : '以管理员重启'}
        </button>
      </div>
    {/if}

    <!-- KPI Row -->
    <div class="grid gap-3 sm:grid-cols-2 {isSimple && commitRatioPct < 135 ? 'lg:grid-cols-3' : 'lg:grid-cols-4'}">
      <div class="rounded-lg border border-border bg-surface/65 p-3">
        <div class="flex items-center justify-between text-[11.5px] text-ink-subtle">
          <span>当前 CPU 总占用</span>
          {#if cfg?.enabled}
            <span class="font-mono text-[10.5px] text-warn">阈值 {displayTrigger}%</span>
          {/if}
        </div>
        <div class="mt-1 flex items-baseline gap-1.5 font-mono tabular-nums">
          <span class="text-[20px] font-semibold {cpuToneText}">{liveCpu}%</span>
          {#if status?.engaged}
            <span class="text-[11px] text-danger">已介入</span>
          {:else if status && status.aboveSustainSecs > 0}
            <span class="text-[11px] text-warn">持续 {status.aboveSustainSecs}s</span>
          {/if}
        </div>
        <div class="relative mt-2 h-1.5 w-full overflow-visible rounded-full bg-border">
          <div
            class="h-full rounded-full transition-[width] duration-300 ease-out {cpuBarColor}"
            style="width: {Math.min(100, Math.max(0, liveCpu))}%"
          ></div>
          {#if cfg?.enabled}
            <span
              class="pointer-events-none absolute -top-0.5 h-2.5 w-0.5 rounded-full bg-warn"
              style="left: {displayTrigger}%"
              title={`触发阈值 ${displayTrigger}%`}
            ></span>
          {/if}
        </div>
      </div>

      <div class="rounded-lg border border-border bg-surface/65 p-3">
        <div class="text-[11.5px] text-ink-subtle">当前限流进程 / 预留核</div>
        <div class="mt-1 font-mono text-[20px] font-semibold tabular-nums text-ink">
          {status?.activeThrottledPids ?? 0}
          <span class="text-[12px] font-normal text-ink-subtle">
            · 留 {cfg?.reserveCores ?? 0}/{cores} 核
          </span>
        </div>
        <div class="mt-1 text-[11px] text-ink-subtle">
          {#if status && status.skippedElevatedPids > 0}
            跳过 {status.skippedElevatedPids} 个受保护/高权限进程
          {:else}
            {cfg ? modeLabel(cfg.throttleMode) : '低于正常优先级'}
          {/if}
        </div>
      </div>

      <div class="rounded-lg border border-border bg-surface/65 p-3">
        <div class="text-[11.5px] text-ink-subtle">逻辑核心 / 累计介入</div>
        <div class="mt-1 font-mono text-[20px] font-semibold tabular-nums text-ink">
          {cores} <span class="text-[12px] font-normal text-ink-subtle">核</span>
        </div>
        <div class="mt-1 text-[11px] text-ink-subtle tabular-nums">
          累计护航 {status?.totalInterventions ?? 0} 次 · 退出自动还原
        </div>
      </div>

      {#if !isSimple || commitRatioPct >= 135}
        <div class="rounded-lg border border-border bg-surface/65 p-3">
          <div class="text-[11.5px] text-ink-subtle">虚拟内存提交 / 物理</div>
          <div
            class="mt-1 font-mono text-[20px] font-semibold tabular-nums {commitRatioPct >= 165
              ? 'text-danger'
              : commitRatioPct >= 135
                ? 'text-warn'
                : 'text-ink'}"
          >
            {commitRatioPct > 0 ? `${commitRatioPct}%` : '—'}
          </div>
          <div class="mt-1 text-[11px] text-ink-subtle tabular-nums">
            {#if diag && diag.compressedMemoryBytes > 0}
              压缩内存 {formatBytes(diag.compressedMemoryBytes)}
            {:else}
              过高时易触发换页卡顿
            {/if}
          </div>
        </div>
      {/if}
    </div>

    <!-- Live SVG CPU Chart -->
    {#if cfg?.enabled || samples.length > 0}
      <div class="rounded-xl border border-border bg-surface/55 p-3 space-y-1.5">
        <div class="flex flex-wrap items-center justify-between gap-2 text-[11.5px]">
          <div class="flex items-center gap-2 text-ink-muted">
            <Activity size={13.5} class="text-ok" />
            <span class="font-medium text-ink">实时 CPU 占用曲线</span>
            <span class="text-ink-subtle tabular-nums">（{chartGeometry.count}/{MAX_CHART_POINTS} 点）</span>
          </div>
          <div class="flex flex-wrap items-center gap-3 text-[10.5px] text-ink-subtle">
            <span class="inline-flex items-center gap-1">
              <span class="inline-block h-2 w-2 rounded-full bg-ok"></span>CPU %
            </span>
            <span class="inline-flex items-center gap-1 text-warn">
              <span class="inline-block h-0.5 w-3 border-t border-dashed border-warn"></span>触发 {displayTrigger}%
            </span>
            {#if !isSimple && cfg}
              <span class="inline-flex items-center gap-1 text-accent">
                <span class="inline-block h-0.5 w-3 border-t border-dashed border-accent"></span>恢复 {cfg.releaseCpuPercent}%
              </span>
            {/if}
            {#if chartGeometry.engagedDots.length > 0}
              <span class="inline-flex items-center gap-1 text-danger">
                <span class="inline-block h-2 w-2 rounded-full bg-danger"></span>限流介入
              </span>
            {/if}
          </div>
        </div>

        <svg viewBox="0 0 {CHART_W} {CHART_H}" class="h-32 w-full select-none overflow-visible" role="img" aria-label="CPU 实时占用率曲线">
          <defs>
            <linearGradient id="wdCpuAreaGrad" x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stop-color="#30d158" stop-opacity="0.28" />
              <stop offset="100%" stop-color="#30d158" stop-opacity="0.02" />
            </linearGradient>
          </defs>
          {#each [
            { y: chartGeometry.y100, label: '100%' },
            { y: chartGeometry.y50, label: '50%' },
            { y: chartGeometry.y0, label: '0%' },
          ] as g}
            <line x1={PAD_L} y1={g.y} x2={CHART_W - PAD_R} y2={g.y} stroke="currentColor" class="text-border" stroke-width="1" />
            <text x={PAD_L - 6} y={g.y + 3} text-anchor="end" class="fill-ink-subtle font-mono text-[9px]">{g.label}</text>
          {/each}
          {#if cfg?.enabled}
            <line
              x1={PAD_L}
              y1={chartGeometry.yTrig}
              x2={CHART_W - PAD_R}
              y2={chartGeometry.yTrig}
              stroke="var(--status-warn)"
              stroke-dasharray="4 3"
              stroke-width="1.2"
            />
            {#if !isSimple}
              <line
                x1={PAD_L}
                y1={chartGeometry.yRel}
                x2={CHART_W - PAD_R}
                y2={chartGeometry.yRel}
                stroke="var(--accent-main)"
                stroke-dasharray="2 4"
                stroke-width="1"
                opacity="0.6"
              />
            {/if}
          {/if}
          {#if chartGeometry.areaPath}
            <path d={chartGeometry.areaPath} fill="url(#wdCpuAreaGrad)" />
            <path d={chartGeometry.linePath} fill="none" stroke="#30d158" stroke-width="1.8" stroke-linejoin="round" stroke-linecap="round" />
          {/if}
          {#each chartGeometry.engagedDots as d}
            <circle cx={d.x} cy={d.y} r="2.2" fill="var(--status-danger)" />
          {/each}
          {#if chartGeometry.last}
            <circle
              cx={chartGeometry.last.x}
              cy={chartGeometry.last.y}
              r="3.2"
              fill={status?.engaged ? 'var(--status-danger)' : '#30d158'}
            />
          {/if}
        </svg>
      </div>
    {/if}

    <!-- Currently Throttled Groups -->
    {#if status && status.activeGroups.length > 0}
      <div class="rounded-lg border border-danger/30 bg-danger/8 p-3 space-y-2">
        <div class="text-[12px] font-medium text-ink">
          当前正在限流的进程分组（{status.activeGroups.length} 组 · {status.activeThrottledPids} 个 PID）
        </div>
        <div class="flex flex-wrap gap-1.5">
          {#each status.activeGroups as g (g.name)}
            <span class="inline-flex items-center gap-1.5 rounded-full border border-danger/35 bg-panel px-2.5 py-0.5 font-mono text-[11px] text-ink">
              <span class="font-semibold">{g.name}</span>
              {#if g.pidCount > 1}
                <span class="text-danger">×{g.pidCount}</span>
              {/if}
              <span class="text-ink-subtle">{g.cpuPercent.toFixed(1)}%</span>
              <span class="rounded bg-surface px-1 text-[9.5px] text-ink-muted">
                {g.reason === 'rule' ? '规则' : '自动'}{g.affinityLimited ? '·留核' : ''}
              </span>
            </span>
          {/each}
        </div>
      </div>
    {/if}

    <!-- Guard Policy Controls -->
    {#if cfg}
      <div class="space-y-3.5 rounded-xl border border-border bg-surface/45 p-3.5">
        <!-- Trigger Threshold -->
        <div class="space-y-2">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="text-[12.5px] font-medium text-ink">
              触发阈值：CPU 总占用 ≥ <strong class="font-mono text-warn">{displayTrigger}%</strong>
              <span class="ml-1 text-[11px] font-normal text-ink-subtle">（回落至 ≤ {cfg.releaseCpuPercent}% 持续 2 秒自动恢复）</span>
            </span>
            <div class="flex flex-wrap gap-1">
              {#each [70, 80, 85, 90] as preset}
                <button
                  type="button"
                  onclick={() => void savePatch({ triggerCpuPercent: preset })}
                  class="rounded-md px-2 py-0.5 font-mono text-[11px] cursor-pointer {displayTrigger === preset
                    ? 'bg-accent text-white'
                    : 'border border-border bg-panel text-ink-muted hover:text-ink'}"
                >
                  {preset}%
                </button>
              {/each}
            </div>
          </div>
          <input
            type="range"
            min="55"
            max="98"
            step="1"
            value={displayTrigger}
            oninput={(e) => {
              draggingTrigger = true;
              triggerDraft = Number((e.currentTarget as HTMLInputElement).value);
            }}
            onchange={(e) => {
              draggingTrigger = false;
              const v = Number((e.currentTarget as HTMLInputElement).value);
              void savePatch({ triggerCpuPercent: v });
            }}
            class="w-full accent-accent cursor-pointer"
          />
        </div>

        <!-- Throttle Mode 3 cards -->
        <div class="grid gap-2.5 md:grid-cols-3">
          {#each [
            {
              id: 'below_normal',
              title: '低于正常优先级（推荐）',
              badge: '编译几乎不掉速',
              desc: '仅调低调度优先级，后台继续跑满剩余核心；只要鼠标、桌面或前台需要 CPU 立刻让路。',
            },
            {
              id: 'ecoqos',
              title: '低于正常 + EcoQoS',
              badge: '大小核降温',
              desc: '额外开启 Win11 效率模式，在 Intel 混合架构上优先把后台任务放到能效核（E 核）。',
            },
            {
              id: 'idle',
              title: '最低优先级 + EcoQoS',
              badge: '极致静音防卡',
              desc: '仅在系统完全空闲时调度后台任务，前台最丝滑，但重度编译耗时会明显增加。',
            },
          ] as m (m.id)}
            {@const active = cfg.throttleMode === m.id}
            <button
              type="button"
              onclick={() => void savePatch({ throttleMode: m.id })}
              class="rounded-xl border p-3 text-left transition-all cursor-pointer {active
                ? 'border-accent bg-accent-soft ring-1 ring-accent/25'
                : 'border-border bg-panel hover:border-border-strong'}"
            >
              <div class="flex items-center justify-between gap-1.5">
                <span class="text-[12.5px] font-semibold text-ink">{m.title}</span>
                <span class="shrink-0 rounded bg-surface px-1.5 py-0.5 text-[10px] text-ink-subtle ring-1 ring-border">
                  {m.badge}
                </span>
              </div>
              <p class="mt-1 text-[11px] leading-relaxed text-ink-subtle">{m.desc}</p>
            </button>
          {/each}
        </div>

        <!-- Reserve Cores + Sustain + Interval -->
        <div class="grid gap-3 md:grid-cols-3">
          <div class="space-y-1.5">
            <div class="text-[11.5px] font-medium text-ink">预留核心给桌面/鼠标</div>
            <div class="flex flex-wrap gap-1">
              {#each reserveChoices as n}
                <button
                  type="button"
                  onclick={() => void savePatch({ reserveCores: n })}
                  class="rounded-md px-2 py-1 text-[11px] cursor-pointer {cfg.reserveCores === n
                    ? 'bg-accent text-white font-medium'
                    : 'border border-border bg-panel text-ink-muted hover:text-ink'}"
                >
                  {n === 0 ? '不限核' : `${n} 核${n === status?.recommendedReserveCores ? '（推荐）' : ''}`}
                </button>
              {/each}
            </div>
            <p class="text-[10.5px] text-ink-subtle">清空前 {cfg.reserveCores} 个逻辑核（优先留出高速 P 核）</p>
          </div>

          <div class="space-y-1.5">
            <div class="text-[11.5px] font-medium text-ink">持续超标多久介入</div>
            <div class="flex flex-wrap gap-1">
              {#each [
                { v: 0, label: '立即' },
                { v: 1, label: '1 秒（推荐）' },
                { v: 2, label: '2 秒' },
                { v: 4, label: '4 秒' },
              ] as s}
                <button
                  type="button"
                  onclick={() => void savePatch({ sustainSecs: s.v })}
                  class="rounded-md px-2 py-1 text-[11px] cursor-pointer {cfg.sustainSecs === s.v
                    ? 'bg-accent text-white font-medium'
                    : 'border border-border bg-panel text-ink-muted hover:text-ink'}"
                >
                  {s.label}
                </button>
              {/each}
            </div>
          </div>

          <div class="space-y-1.5">
            <div class="text-[11.5px] font-medium text-ink">采样频率与前台保护</div>
            <div class="flex flex-wrap items-center gap-1">
              {#each [
                { v: 500, label: '0.5s 极速' },
                { v: 1000, label: '1s 推荐' },
                { v: 2000, label: '2s 省电' },
              ] as iv}
                <button
                  type="button"
                  onclick={() => void savePatch({ sampleIntervalMs: iv.v })}
                  class="rounded-md px-2 py-1 text-[11px] cursor-pointer {cfg.sampleIntervalMs === iv.v
                    ? 'bg-accent text-white font-medium'
                    : 'border border-border bg-panel text-ink-muted hover:text-ink'}"
                >
                  {iv.label}
                </button>
              {/each}
            </div>
            <label class="inline-flex items-center gap-1.5 pt-0.5 text-[11px] text-ink-muted cursor-pointer">
              <input
                type="checkbox"
                checked={cfg.protectForeground}
                onchange={(e) =>
                  void savePatch({ protectForeground: (e.currentTarget as HTMLInputElement).checked })}
                class="accent-accent"
              />
              <span>永不降权当前前台应用（含浏览器/IDE 同名子进程）</span>
            </label>
          </div>
        </div>

        {#if !isSimple}
          <div class="flex flex-wrap items-center gap-4 border-t border-border/70 pt-2.5 text-[11.5px] text-ink-muted">
            <label class="inline-flex items-center gap-1.5">
              <span>分组最低 CPU 门槛：</span>
              <select
                value={cfg.groupMinCpuPercent}
                onchange={(e) =>
                  void savePatch({ groupMinCpuPercent: Number((e.currentTarget as HTMLSelectElement).value) })}
                class="rounded border border-border bg-panel px-2 py-0.5 font-mono text-[11px] text-ink"
              >
                {#each [5, 8, 12, 18, 25, 35] as m}
                  <option value={m}>{m}%</option>
                {/each}
              </select>
              <span class="text-[10.5px] text-ink-subtle">（按同名进程总和判定，可精准捕获 24× rustc）</span>
            </label>
          </div>
        {/if}

        <!-- Always-Throttle Rules for Known Compilers / Batch Tools -->
        <div class="space-y-2 border-t border-border/70 pt-3">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div>
              <div class="text-[12px] font-medium text-ink">
                常驻限流规则（{cfg.alwaysThrottleRules.length} 个）
              </div>
              <div class="text-[10.5px] text-ink-subtle">
                开启守护后，命中列表的编译/压制工具<strong>一启动即降权留核</strong>，不等 CPU 飙满才介入。
              </div>
            </div>
            <div class="flex items-center gap-1.5">
              <input
                bind:value={ruleDraft}
                onkeydown={(e) => e.key === 'Enter' && void addRuleDraft()}
                placeholder="如 rustc.exe"
                class="w-36 rounded-md border border-border bg-panel px-2 py-1 font-mono text-[11.5px] text-ink outline-none focus:border-accent"
              />
              <button
                type="button"
                onclick={() => void addRuleDraft()}
                disabled={!ruleDraft.trim() || saving}
                class="flex items-center gap-1 rounded-md bg-accent px-2.5 py-1 text-[11.5px] text-white disabled:opacity-40 cursor-pointer"
              >
                <Plus size={12} /> 添加
              </button>
            </div>
          </div>

          <div class="flex flex-wrap gap-1.5">
            {#each cfg.alwaysThrottleRules as r (r)}
              <span class="inline-flex items-center gap-1 rounded-full border border-accent/40 bg-accent-soft px-2.5 py-0.5 font-mono text-[11px] text-accent">
                {r}
                <button
                  type="button"
                  onclick={() => void toggleRule(r)}
                  class="hover:text-danger cursor-pointer"
                  aria-label={`移除规则 ${r}`}
                >
                  <X size={11} />
                </button>
              </span>
            {/each}
            {#each SUGGESTED_RULES.filter((s) => !cfg!.alwaysThrottleRules.includes(s)) as s (s)}
              <button
                type="button"
                onclick={() => void toggleRule(s)}
                class="inline-flex items-center gap-1 rounded-full border border-dashed border-border bg-panel px-2 py-0.5 font-mono text-[10.5px] text-ink-subtle hover:border-accent hover:text-ink cursor-pointer"
                title="点击加入常驻限流规则"
              >
                <Plus size={10} />{s}
              </button>
            {/each}
          </div>
        </div>

        <!-- Collapsible Whitelist -->
        <div class="border-t border-border/70 pt-2.5">
          <button
            type="button"
            onclick={() => (showWhitelist = !showWhitelist)}
            class="flex items-center gap-1.5 text-[12px] font-medium text-ink-muted hover:text-ink cursor-pointer"
          >
            {#if showWhitelist}<ChevronDown size={13.5} />{:else}<ChevronRight size={13.5} />{/if}
            <Shield size={13} class="text-ok" />
            <span>免降权白名单（{cfg.whitelist.length} 个 · 已默认保护 dwm / GameViewer / Magpie / 音频 / 录屏）</span>
          </button>
          {#if showWhitelist}
            <div class="mt-2.5 space-y-2">
              <div class="flex items-center gap-1.5">
                <input
                  bind:value={wlDraft}
                  onkeydown={(e) => e.key === 'Enter' && void addWlDraft()}
                  placeholder="添加免降权进程名，如 steam.exe"
                  class="w-52 rounded-md border border-border bg-panel px-2.5 py-1 font-mono text-[11.5px] text-ink outline-none focus:border-accent"
                />
                <button
                  type="button"
                  onclick={() => void addWlDraft()}
                  disabled={!wlDraft.trim() || saving}
                  class="flex items-center gap-1 rounded-md border border-border bg-panel px-2.5 py-1 text-[11.5px] text-ink hover:border-accent disabled:opacity-40 cursor-pointer"
                >
                  <Plus size={12} /> 加入白名单
                </button>
              </div>
              <div class="flex flex-wrap gap-1.5">
                {#each cfg.whitelist as item (item)}
                  <span class="inline-flex items-center gap-1 rounded-full border border-border bg-panel px-2 py-0.5 font-mono text-[10.5px] text-ink-muted">
                    {item}
                    <button
                      type="button"
                      onclick={() => void toggleWhitelist(item)}
                      class="text-ink-subtle hover:text-danger cursor-pointer"
                      aria-label={`移除白名单 ${item}`}
                    >
                      <X size={10} />
                    </button>
                  </span>
                {/each}
              </div>
            </div>
          {/if}
        </div>
      </div>
    {/if}

    <!-- Honest OS boundary note -->
    <div>
      <button
        type="button"
        onclick={() => (showBoundary = !showBoundary)}
        class="inline-flex items-center gap-1.5 text-[11.5px] text-ink-subtle hover:text-ink cursor-pointer"
      >
        <BookOpen size={12.5} />
        <span>{showBoundary ? '收起原理与边界说明' : '查看工作原理与系统边界'}</span>
      </button>
      {#if showBoundary}
        <div class="mt-2 rounded-lg border border-border bg-surface/60 p-3 text-[11.5px] leading-relaxed text-ink-muted space-y-1">
          <p><strong>能有效拦截：</strong>用户态全核并发编译（<code class="font-mono">rustc / cl / node</code>）、视频压制、压缩解压等把 CPU 占满导致的桌面掉帧与鼠标跳动；退出或关闭时自动还原每个进程的原始优先级、EcoQoS 与核心亲和性（带进程创建时间校验，杜绝 PID 复用误改）。</p>
          <p><strong>系统内核边界</strong>　WinDeck 不调整 Defender 核心、内存压缩或硬件中断的优先级。编译期间出现卡顿时，可先减少并行编译任务。</p>
        </div>
      {/if}
    </div>
  </section>

  <!-- 2. On-Demand Stutter Culprit Diagnosis (Grouped Process Snapshot) -->
  <section class="rounded-xl border border-border bg-panel p-4 space-y-3.5">
    <div class="flex flex-wrap items-start justify-between gap-2">
      <div class="space-y-0.5">
        <div class="flex items-center gap-2">
          <Gauge size={16} class="text-accent" />
          <h3 class="text-[14.5px] font-semibold text-ink">卡顿真凶一键诊断（按进程名分组）</h3>
          {#if diag}
            <span class="font-mono text-[10.5px] text-ink-subtle">
              采样于 {diag.sampledAt}（{diag.sampleWindowMs} ms{!isSimple && diag.usedNtQuery ? ' · NtQuery' : ''}）
            </span>
          {/if}
        </div>
        <p class="text-[12px] text-ink-subtle">
          自动合并同名多开进程（如 24× rustc / 32× msedgewebview2），直接透视 <strong>MsMpEng.exe</strong> 与 <strong>Memory Compression</strong> 压缩内存，免 PowerShell。
        </p>
      </div>
      <button
        type="button"
        onclick={() => void runDiagnosis()}
        disabled={!appStore.inTauri || diagLoading}
        class="flex items-center gap-1.5 rounded-lg bg-accent px-3 py-1.5 text-[12px] font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
      >
        <RefreshCw size={13} class={diagLoading ? 'animate-spin' : ''} />
        <span>{diagLoading ? '采样中…' : '立即采样诊断'}</span>
      </button>
    </div>

    {#if diag}
      <!-- Actionable Findings -->
      <div class="space-y-2">
        {#each diag.findings as f (f.id)}
          <div
            class="flex flex-wrap items-center justify-between gap-2.5 rounded-lg border px-3 py-2.5 text-[12px] {f.severity === 'high'
              ? 'border-danger/40 bg-danger/10'
              : f.severity === 'warn'
                ? 'border-warn/40 bg-warn/10'
                : 'border-ok/35 bg-ok/10'}"
          >
            <div class="flex min-w-0 flex-1 items-start gap-2">
              {#if f.severity === 'ok'}
                <CheckCircle2 size={15} class="mt-0.5 shrink-0 text-ok" />
              {:else}
                <AlertTriangle size={15} class="mt-0.5 shrink-0 {f.severity === 'high' ? 'text-danger' : 'text-warn'}" />
              {/if}
              <div class="min-w-0 space-y-0.5">
                <div class="font-semibold text-ink">{f.title}</div>
                <p class="text-[11.5px] text-ink-muted">{f.detail}</p>
              </div>
            </div>
            {#if f.actionLabel && f.actionTarget}
              <button
                type="button"
                onclick={() => handleFindingAction(f.actionTarget)}
                class="shrink-0 rounded-md border border-border bg-panel px-2.5 py-1 text-[11.5px] font-medium text-accent hover:border-accent cursor-pointer"
              >
                {f.actionLabel}
              </button>
            {/if}
          </div>
        {/each}
      </div>

      <!-- Compact System Counters -->
      <div class="flex flex-wrap items-center gap-x-5 gap-y-1.5 rounded-lg border border-border bg-surface/55 px-3 py-2 font-mono text-[11.5px] text-ink-muted tabular-nums">
        <span>CPU <strong class="text-ink">{diag.totalCpuPercent.toFixed(1)}%</strong></span>
        <span>物理内存 <strong class="text-ink">{formatBytes(diag.ramUsedBytes)}</strong> / {formatBytes(diag.ramTotalBytes)} ({diag.ramLoadPercent}%)</span>
        <span>
          已提交虚拟内存
          <strong class={diag.commitRatioToPhys >= 1.45 ? 'text-warn' : 'text-ink'}>
            {formatBytes(diag.commitBytes)}
          </strong>
          ({diag.commitRatioToPhys.toFixed(2)}× 物理)
        </span>
        <span>
          压缩内存
          <strong class={diag.compressedMemoryBytes >= 4 * 1024 * 1024 * 1024 ? 'text-warn' : 'text-ink'}>
            {formatBytes(diag.compressedMemoryBytes)}
          </strong>
        </span>
        <span>进程 <strong class="text-ink">{diag.processCount}</strong></span>
      </div>

      <!-- Sort & Search -->
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex flex-wrap gap-1">
          {#each [
            { id: 'cpu', label: '按 CPU' },
            { id: 'commit', label: '按提交内存' },
            { id: 'ws', label: '按物理内存' },
            { id: 'io', label: '按磁盘 I/O' },
          ] as s}
            <button
              type="button"
              onclick={() => (sortBy = s.id as typeof sortBy)}
              class="rounded-md px-2.5 py-1 text-[11.5px] cursor-pointer {sortBy === s.id
                ? 'bg-accent text-white font-medium'
                : 'border border-border bg-surface text-ink-muted hover:text-ink'}"
            >
              {s.label}
            </button>
          {/each}
        </div>
        <input
          bind:value={procQuery}
          placeholder="筛选进程名…"
          class="w-44 rounded-md border border-border bg-surface px-2.5 py-1 text-[12px] text-ink outline-none focus:border-accent"
        />
      </div>

      <!-- Grouped Table -->
      <div class="max-h-80 overflow-y-auto rounded-lg border border-border">
        <table class="w-full text-left text-[12px]">
          <thead class="sticky top-0 z-10 border-b border-border bg-panel-alt/95 text-[11px] text-ink-subtle backdrop-blur-sm">
            <tr>
              <th class="px-3 py-2 font-medium">进程分组</th>
              <th class="px-2.5 py-2 text-right font-medium">CPU</th>
              <th class="px-2.5 py-2 text-right font-medium">提交内存</th>
              <th class="hidden px-2.5 py-2 text-right font-medium sm:table-cell">物理内存</th>
              <th class="hidden px-2.5 py-2 text-right font-medium md:table-cell">磁盘 I/O</th>
              <th class="px-3 py-2 text-right font-medium">策略</th>
            </tr>
          </thead>
          <tbody class="divide-y divide-border font-mono tabular-nums">
            {#each sortedGroups as g (g.name)}
              <tr class="hover:bg-surface/60">
                <td class="px-3 py-1.5 font-sans">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <span class="font-medium text-ink">{g.name}</span>
                    {#if g.instanceCount > 1}
                      <span class="rounded bg-surface px-1.5 py-0.5 font-mono text-[10px] text-ink-muted ring-1 ring-border">
                        ×{g.instanceCount}
                      </span>
                    {/if}
                    {#if g.tag}
                      <span
                        class="rounded px-1.5 py-0.5 text-[10px] {g.tag === '编译/批处理'
                          ? 'bg-accent-soft text-accent'
                          : g.tag === '杀毒扫描' || g.tag === '内存压缩'
                            ? 'bg-warn/15 text-warn'
                            : g.tag === '可能含鼠标钩子'
                              ? 'bg-danger/12 text-danger'
                              : 'bg-surface text-ink-subtle'}"
                      >
                        {g.tag}
                      </span>
                    {/if}
                    {#if g.isThrottled}
                      <span class="rounded bg-danger/15 px-1.5 py-0.5 text-[10px] text-danger">限流中</span>
                    {/if}
                  </div>
                </td>
                <td class="px-2.5 py-1.5 text-right {g.cpuPercent >= 20 ? 'font-semibold text-danger' : g.cpuPercent >= 8 ? 'text-warn' : 'text-ink'}">
                  {g.cpuPercent.toFixed(1)}%
                </td>
                <td class="px-2.5 py-1.5 text-right {g.commitBytes >= 4 * 1024 * 1024 * 1024 ? 'font-semibold text-warn' : 'text-ink-muted'}">
                  {formatBytes(g.commitBytes)}
                </td>
                <td class="hidden px-2.5 py-1.5 text-right text-ink-subtle sm:table-cell">
                  {formatBytes(g.workingSetBytes)}
                </td>
                <td class="hidden px-2.5 py-1.5 text-right text-ink-subtle md:table-cell">
                  {formatRate(g.ioBytesPerSec)}
                </td>
                <td class="px-3 py-1.5 text-right font-sans">
                  {#if g.isProtected}
                    <span class="inline-flex items-center gap-1 text-[10.5px] text-ink-subtle" title="系统核心/受保护进程">
                      <Shield size={11.5} /> 受保护
                    </span>
                  {:else}
                    <div class="inline-flex items-center gap-1">
                      <button
                        type="button"
                        onclick={() => void toggleRule(g.name)}
                        disabled={saving}
                        class="rounded border px-1.5 py-0.5 text-[10.5px] cursor-pointer {g.isRuleTarget
                          ? 'border-accent/45 bg-accent-soft text-accent'
                          : 'border-border bg-surface text-ink-subtle hover:text-ink'}"
                        title="命中规则后开启守护即自动降权留核"
                      >
                        {g.isRuleTarget ? '已设规则' : '常驻限流'}
                      </button>
                      <button
                        type="button"
                        onclick={() => void toggleWhitelist(g.name)}
                        disabled={saving}
                        class="rounded border px-1.5 py-0.5 text-[10.5px] cursor-pointer {g.isWhitelisted
                          ? 'border-ok/45 bg-ok/10 text-ok'
                          : 'border-border bg-surface text-ink-subtle hover:text-ink'}"
                      >
                        {g.isWhitelisted ? '白名单' : '豁免'}
                      </button>
                    </div>
                  {/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>

      <!-- Mouse Hook Suspects Strip -->
      {#if diag.hookSuspects.length > 0}
        <div class="rounded-lg border border-border bg-surface/50 p-3 space-y-2">
          <div class="flex items-center gap-1.5 text-[12px] font-medium text-ink">
            <MousePointer size={13.5} class="text-warn" />
            <span>检测到 {diag.hookSuspects.length} 个常见可能挂载全局鼠标/输入钩子的驻留程序</span>
          </div>
          <p class="text-[11px] text-ink-subtle">
            注：基于常见远程控制、窗口缩放、手势热键软件列表提示（未注入内核）。高负载或内存换页时，这些程序若被阻塞会放大鼠标指针卡顿感；不用时可退出，或保持在白名单内。
          </p>
          <div class="grid gap-2 sm:grid-cols-2">
            {#each diag.hookSuspects as h (h.name)}
              <div class="flex items-start justify-between gap-2 rounded-lg border border-border bg-panel px-2.5 py-2 text-[11.5px]">
                <div class="min-w-0">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <span class="font-mono font-semibold text-ink">{h.name}</span>
                    {#if h.instanceCount > 1}
                      <span class="text-[10px] text-ink-subtle">×{h.instanceCount}</span>
                    {/if}
                    <span class="rounded bg-surface px-1.5 py-0.5 text-[10px] text-ink-muted">{h.category}</span>
                  </div>
                  <p class="mt-0.5 text-[10.5px] text-ink-subtle">{h.note}</p>
                </div>
                {#if h.whitelisted}
                  <span class="shrink-0 rounded-full bg-ok/12 px-2 py-0.5 text-[10px] text-ok">已豁免</span>
                {:else}
                  <button
                    type="button"
                    onclick={() => void toggleWhitelist(h.name)}
                    class="shrink-0 rounded border border-border bg-surface px-2 py-0.5 text-[10.5px] text-accent hover:border-accent cursor-pointer"
                  >
                    加入白名单
                  </button>
                {/if}
              </div>
            {/each}
          </div>
        </div>
      {/if}
    {/if}
  </section>

  <!-- 3. Developer Build Anti-Stutter Shortcuts (Cargo jobs + Defender status) -->
  <div class="grid gap-4 lg:grid-cols-2">
    <section class="rounded-xl border border-border bg-panel p-4 space-y-3">
      <div class="flex items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <Terminal size={15.5} class="text-accent" />
          <h3 class="text-[13.5px] font-semibold text-ink">Rust Cargo 编译并发核数</h3>
        </div>
        {#if cargoSt?.currentJobs}
          <span class="rounded-full bg-ok/15 px-2 py-0.5 font-mono text-[10.5px] font-medium text-ok">
            jobs = {cargoSt.currentJobs} / {cargoSt.logicalCores}
          </span>
        {:else if cargoSt}
          <span class="rounded-full bg-warn/15 px-2 py-0.5 text-[10.5px] text-warn">
            未限制（默认 {cargoSt.logicalCores} 核）
          </span>
        {/if}
      </div>
      <p class="text-[11.5px] leading-relaxed text-ink-subtle">
        无损写入 <code class="font-mono">.cargo/config.toml</code> 的 <code class="font-mono">[build] jobs</code>（保留镜像源等其他配置，写入审计快照可撤销），从源头避免 Cargo 拉满全部 {cores} 核。
      </p>
      {#if cargoSt}
        {#if !isSimple && cargoSt.configPath}
          <div class="truncate font-mono text-[10.5px] text-ink-subtle">{cargoSt.configPath}</div>
        {/if}
        <div class="flex flex-wrap items-center gap-1.5">
          {#each cargoPresets as n}
            <button
              type="button"
              onclick={() => void saveCargoJobs(n)}
              disabled={cargoBusy}
              class="rounded-md px-2.5 py-1 font-mono text-[11.5px] cursor-pointer {cargoSt.currentJobs === n
                ? 'bg-accent text-white font-medium'
                : 'border border-border bg-surface text-ink-muted hover:text-ink'}"
            >
              {n} 核{n === cargoSt.recommendedJobs ? '（推荐）' : ''}
            </button>
          {/each}
          <div class="inline-flex items-center gap-1">
            <input
              type="number"
              min="1"
              max={cargoSt.logicalCores}
              bind:value={cargoDraft}
              class="w-16 rounded-md border border-border bg-surface px-2 py-1 font-mono text-[11.5px] text-ink outline-none focus:border-accent"
            />
            <button
              type="button"
              onclick={() => void saveCargoJobs(Math.max(1, Math.min(cargoSt!.logicalCores, Math.round(cargoDraft))))}
              disabled={cargoBusy}
              class="rounded-md border border-border bg-panel-alt px-2.5 py-1 text-[11.5px] text-ink hover:border-accent cursor-pointer"
            >
              应用
            </button>
          </div>
          {#if cargoSt.currentJobs !== null}
            <button
              type="button"
              onclick={() => void saveCargoJobs(null)}
              disabled={cargoBusy}
              class="rounded-md px-2 py-1 text-[11px] text-ink-subtle hover:text-danger cursor-pointer"
            >
              清除限制
            </button>
          {/if}
        </div>
      {/if}
    </section>

    <section class="rounded-xl border border-border bg-panel p-4 flex flex-col justify-between gap-3">
      <div class="space-y-1.5">
        <div class="flex items-center gap-2">
          <ShieldCheck size={15.5} class="text-ok" />
          <h3 class="text-[13.5px] font-semibold text-ink">Microsoft Defender 防护状态</h3>
        </div>
        <p class="text-[11.5px] leading-relaxed text-ink-subtle">
          编译时生成的大量文件会触发实时扫描。请保持防护开启，等扫描完成后重试，或减少并行编译任务。
        </p>
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <button
          type="button"
          onclick={() => appStore.navigate('security', 'defender', 'Microsoft Defender 防护状态')}
          class="inline-flex items-center gap-1.5 rounded-lg bg-accent px-3 py-1.5 text-[12px] font-medium text-white hover:opacity-90 cursor-pointer"
        >
          <ShieldCheck size={13.5} />
          <span>查看防护状态</span>
        </button>
        <button
          type="button"
          onclick={() => appStore.navigate('power', 'ecoqos', '后台自动节流')}
          class="inline-flex items-center gap-1 rounded-lg border border-border bg-surface px-2.5 py-1.5 text-[11.5px] text-ink-muted hover:text-ink cursor-pointer"
        >
          <Cpu size={12.5} />
          <span>全局 EcoQoS 省电模式</span>
        </button>
      </div>
    </section>
  </div>

  <!-- 4. Recent Guard Intervention Events -->
  {#if events.length > 0}
    <section class="rounded-xl border border-border bg-panel p-4 space-y-2.5">
      <div class="flex items-center justify-between gap-2">
        <h3 class="text-[13px] font-semibold text-ink">最近防卡顿介入记录（{events.length}）</h3>
        <button
          type="button"
          onclick={() => void clearEvents()}
          class="inline-flex items-center gap-1 text-[11.5px] text-ink-subtle hover:text-danger cursor-pointer"
        >
          <Trash2 size={12} /> 清空
        </button>
      </div>
      <div class="max-h-48 overflow-y-auto divide-y divide-border rounded-lg border border-border">
        {#each events as ev (ev.id)}
          <div class="flex flex-wrap items-center justify-between gap-2 px-3 py-1.5 text-[11.5px]">
            <div class="flex min-w-0 items-center gap-2">
              <span class="font-mono text-[10.5px] text-ink-subtle">{ev.timestamp}</span>
              <span
                class="rounded px-1.5 py-0.5 text-[10px] font-medium {ev.kind === 'engage'
                  ? 'bg-danger/15 text-danger'
                  : ev.kind === 'rule'
                    ? 'bg-accent-soft text-accent'
                    : 'bg-ok/15 text-ok'}"
              >
                {ev.kind === 'engage' ? '高载介入' : ev.kind === 'rule' ? '规则接管' : '自动恢复'}
              </span>
              <span class="truncate text-ink">{ev.summary}</span>
            </div>
            {#if ev.groups.length > 0}
              <span class="truncate font-mono text-[10.5px] text-ink-subtle">
                {ev.groups.join(', ')}
              </span>
            {/if}
          </div>
        {/each}
      </div>
    </section>
  {/if}
</div>
