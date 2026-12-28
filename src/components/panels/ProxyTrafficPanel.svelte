<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import {
    Activity,
    AlertTriangle,
    ArrowDown,
    ArrowUp,
    BarChart3,
    CheckCircle2,
    ChevronDown,
    ChevronUp,
    Download,
    Eye,
    EyeOff,
    FolderOpen,
    Globe,
    Network,
    Plug,
    RefreshCw,
    Search,
    Settings2,
    Shield,
    Trash2,
  } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { formatBytes } from '../../lib/format';
  import { appStore } from '../../lib/stores/app.svelte';
  import NetworkExtraPanels from './NetworkExtraPanels.svelte';
  import type {
    ProxyTrafficAppStat,
    ProxyTrafficBucket,
    ProxyTrafficConfig,
    ProxyTrafficMode,
    ProxyTrafficRange,
    ProxyTrafficRatePoint,
    ProxyTrafficReport,
    ProxyTrafficStatus,
  } from '../../lib/types';

  interface Props {
    isSimple?: boolean;
  }

  let { isSimple = false }: Props = $props();

  type SubView = 'proxy' | 'nic';
  type SortBy = 'proxy' | 'live' | 'direct';

  const DEFAULT_CONFIG: ProxyTrafficConfig = {
    enabled: false,
    mode: 'split',
    controllerUrl: '',
    controllerSecret: '',
    pinnedTunAdapter: '',
    customProxyPorts: [],
    customProxyProcesses: [],
    dailyQuotaGb: 0,
    monthlyQuotaGb: 0,
    retentionDays: 90,
    notifyOnQuota: true,
  };

  let subView = $state<SubView>('proxy');
  let status = $state<ProxyTrafficStatus | null>(null);
  let report = $state<ProxyTrafficReport | null>(null);
  let range = $state<ProxyTrafficRange>('today');
  let loadingStatus = $state(false);
  let loadingReport = $state(false);
  let saving = $state(false);
  let clearing = $state(false);
  let confirmClear = $state(false);
  let settingsOpen = $state(false);
  let showSecret = $state(false);
  let testingCtrl = $state(false);
  let ctrlTestMsg = $state<{ ok: boolean; text: string } | null>(null);

  // Filters & sorting
  let appQuery = $state('');
  let onlyProxyApps = $state(true);
  let sortBy = $state<SortBy>('proxy');
  let hoverBucketIdx = $state<number | null>(null);

  // Draft settings inputs
  let draftMode = $state<ProxyTrafficMode>('split');
  let draftControllerUrl = $state('');
  let draftControllerSecret = $state('');
  let draftPinnedTun = $state('');
  let draftPortsText = $state('');
  let draftProcsText = $state('');
  let draftDailyQuota = $state('0');
  let draftMonthlyQuota = $state('0');
  let draftRetentionDays = $state(90);
  let draftNotifyQuota = $state(true);

  let rateHistory = $state<ProxyTrafficRatePoint[]>([]);
  let reportSyncTimer: ReturnType<typeof setInterval> | null = null;
  let lastTickTs = 0;

  function syncDraftFromConfig(cfg: ProxyTrafficConfig) {
    draftMode = (cfg.mode === 'global' || cfg.mode === 'controller' ? cfg.mode : 'split');
    draftControllerUrl = cfg.controllerUrl ?? '';
    draftControllerSecret = cfg.controllerSecret ?? '';
    draftPinnedTun = cfg.pinnedTunAdapter ?? '';
    draftPortsText = (cfg.customProxyPorts ?? []).join(', ');
    draftProcsText = (cfg.customProxyProcesses ?? []).join(', ');
    draftDailyQuota = cfg.dailyQuotaGb > 0 ? String(cfg.dailyQuotaGb) : '';
    draftMonthlyQuota = cfg.monthlyQuotaGb > 0 ? String(cfg.monthlyQuotaGb) : '';
    draftRetentionDays = cfg.retentionDays || 90;
    draftNotifyQuota = cfg.notifyOnQuota ?? true;
  }

  async function loadStatus() {
    if (!appStore.inTauri) return;
    loadingStatus = true;
    try {
      const st = await api.getProxyTrafficStatus();
      status = st;
      rateHistory = st.history ?? [];
      syncDraftFromConfig(st.config);
      appStore.proxyTrafficCfg = st.config;
    } catch (err) {
      appStore.pushToast('error', `读取梯子流量监控失败：${formatApiError(err)}`);
    } finally {
      loadingStatus = false;
    }
  }

  async function loadReport(targetRange: ProxyTrafficRange = range, silent = false) {
    if (!appStore.inTauri) return;
    if (!silent) loadingReport = true;
    try {
      report = await api.getProxyTrafficReport(targetRange);
    } catch (err) {
      if (!silent) {
        appStore.pushToast('error', `读取流量历史统计失败：${formatApiError(err)}`);
      }
    } finally {
      if (!silent) loadingReport = false;
    }
  }

  function buildConfigFromDraft(enabledOverride?: boolean, modeOverride?: ProxyTrafficMode): ProxyTrafficConfig {
    const base = status?.config ?? DEFAULT_CONFIG;
    const ports = draftPortsText
      .split(/[,，\s]+/)
      .map((s) => Number(s.trim()))
      .filter((n) => Number.isInteger(n) && n >= 1 && n <= 65535);
    const procs = draftProcsText
      .split(/[,，\s]+/)
      .map((s) => s.trim().toLowerCase())
      .filter(Boolean);
    const daily = Math.max(0, Number(draftDailyQuota) || 0);
    const monthly = Math.max(0, Number(draftMonthlyQuota) || 0);
    return {
      ...base,
      enabled: enabledOverride !== undefined ? enabledOverride : base.enabled,
      mode: modeOverride ?? draftMode,
      controllerUrl: draftControllerUrl.trim(),
      controllerSecret: draftControllerSecret.trim(),
      pinnedTunAdapter: draftPinnedTun.trim(),
      customProxyPorts: ports,
      customProxyProcesses: procs,
      dailyQuotaGb: daily,
      monthlyQuotaGb: monthly,
      retentionDays: Math.min(365, Math.max(7, Number(draftRetentionDays) || 90)),
      notifyOnQuota: draftNotifyQuota,
    };
  }

  async function persistConfig(nextCfg: ProxyTrafficConfig, toastMsg?: string) {
    if (!appStore.inTauri || saving) return;
    saving = true;
    try {
      const st = await api.saveProxyTrafficConfig(nextCfg);
      status = st;
      rateHistory = st.history ?? [];
      syncDraftFromConfig(st.config);
      appStore.proxyTrafficCfg = st.config;
      if (toastMsg) appStore.pushToast('ok', toastMsg);
      await loadReport(range, true);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      saving = false;
    }
  }

  async function toggleEnabled() {
    const curEnabled = status?.config.enabled ?? false;
    const nextEnabled = !curEnabled;
    const nextCfg = buildConfigFromDraft(nextEnabled);
    if (nextEnabled && nextCfg.mode === 'controller' && !nextCfg.controllerUrl) {
      settingsOpen = true;
      appStore.pushToast('warn', '请先在下方填写本地控制器地址（如 http://127.0.0.1:9090）');
      return;
    }
    await persistConfig(
      nextCfg,
      nextEnabled ? '梯子流量后台监控已开启，将自动记录各软件流量' : '梯子流量监控已暂停（历史记录已保留）',
    );
  }

  async function switchMode(mode: ProxyTrafficMode) {
    draftMode = mode;
    if (mode === 'controller' && !draftControllerUrl.trim()) {
      settingsOpen = true;
      appStore.pushToast('info', '请填写本地 Clash / Mihomo / sing-box 控制器地址并保存');
      return;
    }
    const nextCfg = buildConfigFromDraft(undefined, mode);
    const label =
      mode === 'split'
        ? '规则分流模式（自动排除大陆直连 IP）'
        : mode === 'global'
          ? '全局代理模式（TUN 全量计入梯子）'
          : 'Clash / sing-box 控制器精准模式';
    await persistConfig(nextCfg, `已切换为${label}`);
  }

  async function saveAdvancedSettings() {
    const nextCfg = buildConfigFromDraft();
    await persistConfig(nextCfg, '梯子流量监控配置与配额已保存');
  }

  async function testController() {
    if (!appStore.inTauri || testingCtrl) return;
    testingCtrl = true;
    ctrlTestMsg = null;
    try {
      const res = await api.testProxyController(draftControllerUrl.trim(), draftControllerSecret.trim());
      ctrlTestMsg = { ok: res.ok, text: res.message };
      appStore.pushToast('ok', res.message);
    } catch (err) {
      const msg = formatApiError(err);
      ctrlTestMsg = { ok: false, text: msg };
      appStore.pushToast('warn', msg);
    } finally {
      testingCtrl = false;
    }
  }

  async function clearHistory() {
    if (!appStore.inTauri || clearing) return;
    clearing = true;
    confirmClear = false;
    try {
      const st = await api.clearProxyTrafficHistory();
      status = st;
      await loadReport(range, true);
      appStore.pushToast('ok', '已清空梯子流量历史记录');
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      clearing = false;
    }
  }

  async function restartElevated() {
    if (!appStore.inTauri) return;
    try {
      const msg = await api.restartAsAdmin('network:traffic');
      appStore.pushToast('info', msg);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  async function revealApp(path: string) {
    if (!appStore.inTauri || !path) return;
    try {
      await api.revealInExplorer(path);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  function selectRange(next: ProxyTrafficRange) {
    if (range === next) return;
    range = next;
    hoverBucketIdx = null;
    void loadReport(next);
  }

  function exportCsv() {
    const rows = displayedApps;
    if (rows.length === 0) {
      appStore.pushToast('info', '当前时段没有可导出的流量记录');
      return;
    }
    const header = [
      '软件名称',
      '梯子总流量(Bytes)',
      '梯子下载(Bytes)',
      '梯子上传(Bytes)',
      '国内/直连总流量(Bytes)',
      '梯子占比(%)',
      '最后活跃时间',
      '程序路径',
    ];
    const totalProxy = Math.max(1, totalProxyBytesForRange);
    const esc = (v: string) => `"${v.replace(/"/g, '""')}"`;
    const lines = [
      header.join(','),
      ...rows.map((a) => {
        const pTot = a.proxyRx + a.proxyTx;
        const dTot = a.directRx + a.directTx;
        const pct = ((pTot / totalProxy) * 100).toFixed(2);
        return [
          esc(a.appName),
          pTot,
          a.proxyRx,
          a.proxyTx,
          dTot,
          pct,
          esc(a.lastSeenAt || ''),
          esc(a.appPath || ''),
        ].join(',');
      }),
    ];
    const csv = '\uFEFF' + lines.join('\r\n');
    try {
      const blob = new Blob([csv], { type: 'text/csv;charset=utf-8;' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = `windeck-proxy-traffic-${range}-${new Date().toISOString().slice(0, 10)}.csv`;
      a.click();
      setTimeout(() => URL.revokeObjectURL(url), 1000);
      appStore.pushToast('ok', `已导出 ${rows.length} 条软件流量记录 (CSV)`);
    } catch {
      void navigator.clipboard?.writeText(csv);
      appStore.pushToast('info', '已复制 CSV 内容到剪贴板');
    }
  }

  // Merge live ticks seamlessly without re-fetching full status
  $effect(() => {
    const tk = appStore.proxyTrafficTick;
    if (!tk) return;
    const ts = tk.point?.tsMs ?? 0;
    if (ts && ts !== lastTickTs) {
      lastTickTs = ts;
      rateHistory = [...rateHistory.slice(-59), tk.point];
      if (status) {
        status = {
          ...status,
          running: tk.running,
          captureMode: tk.captureMode,
          statusNote: tk.statusNote,
          lastError: tk.lastError,
          topology: tk.topology,
          liveProxyRxBps: tk.liveProxyRxBps,
          liveProxyTxBps: tk.liveProxyTxBps,
          liveDirectRxBps: tk.liveDirectRxBps,
          liveDirectTxBps: tk.liveDirectTxBps,
          liveCoreRxBps: tk.liveCoreRxBps,
          liveCoreTxBps: tk.liveCoreTxBps,
          today: tk.today,
          month: tk.month,
          topLiveApps: tk.topLiveApps,
          topNodes: tk.topNodes,
          quotaAlert: tk.quotaAlert,
        };
      }
    }
  });

  $effect(() => {
    const cfg = appStore.proxyTrafficCfg;
    if (cfg && status && cfg.enabled !== status.config.enabled) {
      status = { ...status, config: cfg };
      syncDraftFromConfig(cfg);
    }
  });

  onMount(() => {
    void Promise.all([loadStatus(), loadReport(range)]);
    reportSyncTimer = setInterval(() => {
      if (appStore.inTauri && subView === 'proxy' && status?.running) {
        void loadReport(range, true);
      }
    }, 6000);
  });

  onDestroy(() => {
    if (reportSyncTimer) {
      clearInterval(reportSyncTimer);
      reportSyncTimer = null;
    }
  });

  let effectiveRunning = $derived(status?.running ?? false);
  let effectiveCaptureMode = $derived(status?.captureMode ?? 'idle');
  let liveProxyRx = $derived(status?.liveProxyRxBps ?? 0);
  let liveProxyTx = $derived(status?.liveProxyTxBps ?? 0);
  let liveDirectRx = $derived(status?.liveDirectRxBps ?? 0);
  let liveDirectTx = $derived(status?.liveDirectTxBps ?? 0);
  let liveCoreTotal = $derived((status?.liveCoreRxBps ?? 0) + (status?.liveCoreTxBps ?? 0));

  let todayProxyRx = $derived(status?.today.proxyRx ?? 0);
  let todayProxyTx = $derived(status?.today.proxyTx ?? 0);
  let todayProxyTotal = $derived(todayProxyRx + todayProxyTx);
  let todayCoreTotal = $derived((status?.today.coreRx ?? 0) + (status?.today.coreTx ?? 0));

  let monthProxyTotal = $derived((status?.month.proxyRx ?? 0) + (status?.month.proxyTx ?? 0));
  let dailyQuotaBytes = $derived(
    (status?.config.dailyQuotaGb ?? 0) > 0
      ? (status!.config.dailyQuotaGb) * 1024 * 1024 * 1024
      : 0,
  );
  let monthlyQuotaBytes = $derived(
    (status?.config.monthlyQuotaGb ?? 0) > 0
      ? (status!.config.monthlyQuotaGb) * 1024 * 1024 * 1024
      : 0,
  );
  let dailyQuotaPct = $derived(
    dailyQuotaBytes > 0 ? Math.min(100, Math.round((todayProxyTotal / dailyQuotaBytes) * 100)) : 0,
  );
  let monthlyQuotaPct = $derived(
    monthlyQuotaBytes > 0 ? Math.min(100, Math.round((monthProxyTotal / monthlyQuotaBytes) * 100)) : 0,
  );

  // Merge live app stats with report rows when viewing "today" so real-time speed & bytes never lag
  let mergedReportApps = $derived.by((): ProxyTrafficAppStat[] => {
    const baseApps = report?.apps ?? [];
    const liveList = status?.topLiveApps ?? [];
    const liveMap = new Map<string, ProxyTrafficAppStat>();
    for (const item of liveList) liveMap.set(item.appKey, item);

    const out = new Map<string, ProxyTrafficAppStat>();
    for (const a of baseApps) {
      const lv = liveMap.get(a.appKey);
      if (range === 'today' && lv) {
        out.set(a.appKey, {
          ...a,
          proxyRx: Math.max(a.proxyRx, lv.proxyRx),
          proxyTx: Math.max(a.proxyTx, lv.proxyTx),
          directRx: Math.max(a.directRx, lv.directRx),
          directTx: Math.max(a.directTx, lv.directTx),
          liveProxyRxBps: lv.liveProxyRxBps,
          liveProxyTxBps: lv.liveProxyTxBps,
          liveDirectRxBps: lv.liveDirectRxBps,
          liveDirectTxBps: lv.liveDirectTxBps,
          activeConns: lv.activeConns,
          topNodes: lv.topNodes.length > 0 ? lv.topNodes : a.topNodes,
          lastSeenAt: lv.lastSeenAt || a.lastSeenAt,
        });
      } else if (lv) {
        out.set(a.appKey, {
          ...a,
          liveProxyRxBps: lv.liveProxyRxBps,
          liveProxyTxBps: lv.liveProxyTxBps,
          liveDirectRxBps: lv.liveDirectRxBps,
          liveDirectTxBps: lv.liveDirectTxBps,
          activeConns: lv.activeConns,
        });
      } else {
        out.set(a.appKey, a);
      }
    }
    if (range === 'today') {
      for (const lv of liveList) {
        if (!out.has(lv.appKey)) {
          out.set(lv.appKey, lv);
        }
      }
    }
    return Array.from(out.values());
  });

  let totalProxyBytesForRange = $derived.by(() => {
    if (range === 'today') {
      const fromSummary = Math.max(
        todayProxyTotal,
        (report?.summary.proxyRx ?? 0) + (report?.summary.proxyTx ?? 0),
      );
      const fromApps = mergedReportApps.reduce((s, a) => s + a.proxyRx + a.proxyTx, 0);
      return Math.max(fromSummary, fromApps);
    }
    return (report?.summary.proxyRx ?? 0) + (report?.summary.proxyTx ?? 0);
  });

  let totalDirectBytesForRange = $derived.by(() => {
    if (range === 'today') {
      return Math.max(
        (status?.today.directRx ?? 0) + (status?.today.directTx ?? 0),
        (report?.summary.directRx ?? 0) + (report?.summary.directTx ?? 0),
      );
    }
    return (report?.summary.directRx ?? 0) + (report?.summary.directTx ?? 0);
  });

  let topProxyApp = $derived.by(() => {
    let best: ProxyTrafficAppStat | null = null;
    let bestBytes = 0;
    for (const a of mergedReportApps) {
      const tot = a.proxyRx + a.proxyTx;
      if (tot > bestBytes) {
        bestBytes = tot;
        best = a;
      }
    }
    return best;
  });

  let displayedApps = $derived.by(() => {
    const q = appQuery.trim().toLowerCase();
    let list = mergedReportApps.filter((a) => {
      if (onlyProxyApps) {
        const hasProxy =
          a.proxyRx + a.proxyTx > 0 ||
          a.liveProxyRxBps + a.liveProxyTxBps > 0 ||
          a.activeConns > 0;
        if (!hasProxy) return false;
      }
      if (!q) return true;
      return (
        a.appName.toLowerCase().includes(q) ||
        a.appKey.toLowerCase().includes(q) ||
        a.appPath.toLowerCase().includes(q)
      );
    });
    list = [...list].sort((a, b) => {
      if (sortBy === 'live') {
        const la = a.liveProxyRxBps + a.liveProxyTxBps;
        const lb = b.liveProxyRxBps + b.liveProxyTxBps;
        if (lb !== la) return lb - la;
      } else if (sortBy === 'direct') {
        const da = a.directRx + a.directTx;
        const db = b.directRx + b.directTx;
        if (db !== da) return db - da;
      }
      return b.proxyRx + b.proxyTx - (a.proxyRx + a.proxyTx);
    });
    return list;
  });

  // Live 90s sparkline calculations
  let liveProxySeries = $derived(rateHistory.map((p) => p.proxyRxBps + p.proxyTxBps));
  let liveDirectSeries = $derived(rateHistory.map((p) => p.directRxBps + p.directTxBps));
  let sparkMax = $derived(
    Math.max(32 * 1024, ...liveProxySeries, ...liveDirectSeries) * 1.15,
  );

  function buildRatePolyline(vals: number[], maxVal: number): string {
    if (vals.length < 2) return '';
    const w = 360;
    const h = 84;
    const denom = Math.max(1, vals.length - 1);
    return vals
      .map((v, i) => {
        const x = (i / denom) * w;
        const y = h - Math.min(1, v / maxVal) * (h - 10) - 5;
        return `${x.toFixed(1)},${y.toFixed(1)}`;
      })
      .join(' ');
  }

  function buildRateArea(vals: number[], maxVal: number): string {
    const line = buildRatePolyline(vals, maxVal);
    if (!line) return '';
    return `0,84 ${line} 360,84`;
  }

  // Historical bar series
  let historySeries = $derived<ProxyTrafficBucket[]>(report?.series ?? []);
  let seriesMaxBytes = $derived(
    Math.max(
      1024 * 1024,
      ...historySeries.map((b) => Math.max(b.proxyRx + b.proxyTx, b.directRx + b.directTx)),
    ),
  );
  let activeHoverBucket = $derived(
    hoverBucketIdx !== null && historySeries[hoverBucketIdx] ? historySeries[hoverBucketIdx] : null,
  );

  function captureBadgeMeta(mode: string): { label: string; cls: string } {
    switch (mode) {
      case 'etw_split':
        return { label: 'ETW 分流采集中', cls: 'bg-ok/15 text-ok ring-1 ring-ok/30' };
      case 'etw_global':
        return { label: 'ETW 全局采集中', cls: 'bg-accent/15 text-accent ring-1 ring-accent/30' };
      case 'controller_api':
        return { label: '控制器规则精准模式', cls: 'bg-ok/15 text-ok ring-1 ring-ok/30' };
      case 'fallback_nic':
        return { label: '降级模式（仅 TUN 总速率）', cls: 'bg-warn/15 text-warn ring-1 ring-warn/30' };
      default:
        return { label: '监控未开启', cls: 'bg-surface text-ink-subtle ring-1 ring-border' };
    }
  }

  const RANGE_OPTIONS: { id: ProxyTrafficRange; label: string }[] = [
    { id: 'today', label: '今日' },
    { id: 'yesterday', label: '昨日' },
    { id: '7d', label: '近 7 天' },
    { id: 'month', label: '本月' },
    { id: '30d', label: '近 30 天' },
    { id: 'all', label: '全部累计' },
  ];
</script>

<div class="space-y-4" data-qs-busy={confirmClear ? true : undefined}>
  <!-- Top Sub-View Switcher & Master Control Card -->
  <section class="rounded-xl border border-border bg-panel p-4 space-y-3.5">
    <div class="flex flex-wrap items-start justify-between gap-3">
      <div class="min-w-0 flex-1 space-y-1">
        <div class="flex flex-wrap items-center gap-2">
          <h3 class="flex items-center gap-2 text-[15px] font-semibold text-ink">
            <BarChart3 size={16} class="text-accent" />
            <span>梯子 / 代理流量统计</span>
          </h3>
          {#if subView === 'proxy'}
            {@const badge = captureBadgeMeta(effectiveCaptureMode)}
            <span class="inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-[11px] font-medium {badge.cls}">
              {#if effectiveRunning}
                <span class="h-1.5 w-1.5 rounded-full bg-current animate-pulse"></span>
              {/if}
              <span>{badge.label}</span>
            </span>
          {/if}
        </div>
        <p class="text-[12px] text-ink-subtle leading-relaxed">
          {#if status?.statusNote && subView === 'proxy'}
            {status.statusNote}
          {:else}
            实时统计走梯子（TUN 虚拟网卡 / 本地代理端口 / Clash API）消耗的流量，按软件排行并持久化保存到本地 SQLite。
          {/if}
        </p>
      </div>

      <div class="flex flex-wrap items-center gap-2 shrink-0">
        <!-- Sub-view segmented pill -->
        <div class="inline-flex rounded-lg border border-border bg-surface p-0.5 text-[11.5px]">
          <button
            type="button"
            onclick={() => (subView = 'proxy')}
            class="rounded-md px-2.5 py-1 font-medium transition-colors cursor-pointer {subView === 'proxy'
              ? 'bg-panel text-ink shadow-xs'
              : 'text-ink-muted hover:text-ink'}"
          >
            梯子分软件统计
          </button>
          <button
            type="button"
            onclick={() => (subView = 'nic')}
            class="rounded-md px-2.5 py-1 font-medium transition-colors cursor-pointer {subView === 'nic'
              ? 'bg-panel text-ink shadow-xs'
              : 'text-ink-muted hover:text-ink'}"
          >
            网卡网速与连接
          </button>
        </div>

        {#if subView === 'proxy'}
          <button
            type="button"
            onclick={() => void toggleEnabled()}
            disabled={!appStore.inTauri || saving}
            class="inline-flex items-center gap-2 rounded-lg px-3.5 py-1.5 text-[12.5px] font-medium transition-colors cursor-pointer disabled:opacity-50 {effectiveRunning
              ? 'border border-ok/40 bg-ok/15 text-ok hover:bg-ok/25'
              : 'bg-accent text-white hover:opacity-90'}"
          >
            <Activity size={13.5} />
            <span>{effectiveRunning ? '正在后台记录 · 点击暂停' : '开启梯子流量监控'}</span>
          </button>
        {/if}
      </div>
    </div>

    {#if subView === 'proxy'}
      <!-- Detected Proxy Topology Pills -->
      {#if status?.topology}
        {@const topo = status.topology}
        <div class="flex flex-wrap items-center gap-2 border-t border-border/70 pt-3 text-[11.5px]">
          <span class="text-ink-subtle">已自动识别代理通道：</span>
          {#if topo.tunAdapter}
            <span class="inline-flex items-center gap-1 rounded-md border border-accent/30 bg-accent-soft px-2 py-0.5 text-accent">
              <Network size={11.5} />
              <span>TUN: {topo.tunAdapter}</span>
              {#if !isSimple && topo.tunIps.length > 0}
                <code class="font-mono text-[10.5px] opacity-85">({topo.tunIps[0]})</code>
              {/if}
            </span>
          {:else}
            <span class="inline-flex items-center gap-1 rounded-md border border-border bg-surface px-2 py-0.5 text-ink-subtle">
              未检测到活跃 TUN 网卡
            </span>
          {/if}

          {#if topo.detectedProxyProcesses.length > 0}
            <span class="inline-flex items-center gap-1 rounded-md border border-ok/30 bg-ok/10 px-2 py-0.5 text-ok">
              <Globe size={11.5} />
              <span>内核: {topo.detectedProxyProcesses.slice(0, 4).join(', ')}</span>
            </span>
          {/if}

          {#if topo.detectedProxyPorts.length > 0}
            <span class="inline-flex items-center gap-1 rounded-md border border-border bg-surface px-2 py-0.5 font-mono text-[11px] text-ink-muted">
              本地代理端口: {topo.detectedProxyPorts.slice(0, 5).join(', ')}{topo.detectedProxyPorts.length > 5 ? '…' : ''}
            </span>
          {/if}

          {#if topo.systemProxyEnabled && topo.systemProxyServer}
            <span class="inline-flex items-center gap-1 rounded-md border border-border bg-surface px-2 py-0.5 font-mono text-[11px] text-ink-muted">
              系统代理: {topo.systemProxyServer}
            </span>
          {/if}
        </div>
      {/if}

      <!-- Mode Switcher & Settings Toggle Row -->
      <div class="flex flex-wrap items-center justify-between gap-2.5 border-t border-border/70 pt-3">
        <div class="flex flex-wrap items-center gap-1.5">
          <span class="mr-1 text-[11.5px] text-ink-subtle">统计口径：</span>
          {#each [
            { id: 'split', label: '规则分流（推荐）', tip: 'TUN 内自动排除大陆直连 IP，只把海外/Fake-IP 与本地代理端口流量计入梯子' },
            { id: 'global', label: '全局代理', tip: '所有经过 TUN 网卡与本地代理端口的非局域网流量全部计入梯子' },
            { id: 'controller', label: 'Clash / sing-box API', tip: '直连本地 127.0.0.1 控制器读取真实规则链，免管理员且可区分节点' },
          ] as m}
            <button
              type="button"
              title={m.tip}
              disabled={!appStore.inTauri || saving}
              onclick={() => void switchMode(m.id as ProxyTrafficMode)}
              class="rounded-lg border px-2.5 py-1 text-[11.5px] font-medium transition-colors cursor-pointer disabled:opacity-50 {draftMode === m.id
                ? 'border-accent bg-accent-soft text-accent'
                : 'border-border bg-surface text-ink-muted hover:text-ink'}"
            >
              {m.label}
            </button>
          {/each}
        </div>

        <button
          type="button"
          onclick={() => (settingsOpen = !settingsOpen)}
          class="inline-flex items-center gap-1.5 rounded-lg border border-border bg-surface px-2.5 py-1 text-[11.5px] font-medium text-ink-muted hover:border-border-strong hover:text-ink cursor-pointer"
        >
          <Settings2 size={12.5} />
          <span>配额与高级设置</span>
          {#if settingsOpen}<ChevronUp size={12} />{:else}<ChevronDown size={12} />{/if}
        </button>
      </div>

      <!-- Privilege / Error / Quota Warnings -->
      {#if effectiveCaptureMode === 'fallback_nic' && effectiveRunning}
        <div class="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-warn/40 bg-warn/10 px-3.5 py-2.5 text-[12px]">
          <div class="flex min-w-0 flex-1 items-start gap-2 text-warn">
            <AlertTriangle size={15} class="mt-0.5 shrink-0" />
            <div class="space-y-0.5">
              <div class="font-medium">当前为标准用户权限，Windows 限制读取内核 ETW 逐进程字节流</div>
              <div class="text-[11.5px] opacity-90">
                已自动降级为「TUN 网卡总流量 + 各软件活动连接数」。如需精准统计每个软件消耗了多少 MB/GB，可二选一：
              </div>
            </div>
          </div>
          <div class="flex flex-wrap items-center gap-2 shrink-0">
            <button
              type="button"
              onclick={() => {
                draftMode = 'controller';
                settingsOpen = true;
              }}
              class="rounded-lg border border-warn/50 bg-panel px-2.5 py-1 text-[11.5px] font-medium text-ink hover:border-accent cursor-pointer"
            >
              配置本地控制器 API（免提权）
            </button>
            <button
              type="button"
              onclick={() => void restartElevated()}
              class="inline-flex items-center gap-1 rounded-lg border border-warn/50 bg-warn/20 px-2.5 py-1 text-[11.5px] font-medium text-warn hover:bg-warn/30 cursor-pointer"
            >
              <Shield size={12} />
              <span>以管理员重启</span>
            </button>
          </div>
        </div>
      {/if}

      {#if status?.quotaAlert}
        <div class="flex items-center gap-2 rounded-lg border border-warn/45 bg-warn/12 px-3.5 py-2 text-[12px] font-medium text-warn">
          <AlertTriangle size={14} class="shrink-0" />
          <span>{status.quotaAlert}</span>
        </div>
      {/if}

      {#if status?.lastError}
        <div class="flex items-center gap-2 rounded-lg border border-danger/40 bg-danger/10 px-3.5 py-2 text-[12px] text-danger">
          <AlertTriangle size={14} class="shrink-0" />
          <span class="truncate">{status.lastError}</span>
        </div>
      {/if}

      <!-- Collapsible Settings & Quota Panel -->
      {#if settingsOpen}
        <div class="rounded-xl border border-border bg-surface/65 p-4 space-y-4">
          <div class="grid gap-3.5 md:grid-cols-3">
            <label class="space-y-1 text-[12px]">
              <span class="block font-medium text-ink">每日梯子流量警戒线 (GB)</span>
              <input
                bind:value={draftDailyQuota}
                type="number"
                min="0"
                step="0.5"
                placeholder="0 表示不限制（例如 20）"
                class="w-full rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[12.5px] text-ink outline-none focus:border-accent"
              />
            </label>
            <label class="space-y-1 text-[12px]">
              <span class="block font-medium text-ink">每月梯子流量配额 (GB)</span>
              <input
                bind:value={draftMonthlyQuota}
                type="number"
                min="0"
                step="10"
                placeholder="0 表示不限制（例如 500）"
                class="w-full rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[12.5px] text-ink outline-none focus:border-accent"
              />
            </label>
            <label class="space-y-1 text-[12px]">
              <span class="block font-medium text-ink">本地 SQLite 历史保留天数</span>
              <select
                bind:value={draftRetentionDays}
                class="w-full rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[12.5px] text-ink outline-none focus:border-accent"
              >
                <option value={30}>保留最近 30 天</option>
                <option value={90}>保留最近 90 天（推荐）</option>
                <option value={180}>保留最近 180 天</option>
                <option value={365}>保留最近 365 天</option>
              </select>
            </label>
          </div>

          <div class="grid gap-3.5 md:grid-cols-2 border-t border-border/60 pt-3.5">
            <div class="space-y-2">
              <div class="flex items-center justify-between">
                <span class="text-[12px] font-medium text-ink">Clash / Mihomo / sing-box 本地控制器（可选）</span>
                <span class="text-[10.5px] text-ink-subtle">仅允许 127.0.0.1 回环</span>
              </div>
              <div class="flex gap-2">
                <input
                  bind:value={draftControllerUrl}
                  type="text"
                  placeholder="http://127.0.0.1:9090"
                  class="min-w-0 flex-1 rounded-lg border border-border bg-panel px-2.5 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent"
                />
                <button
                  type="button"
                  onclick={() => void testController()}
                  disabled={!appStore.inTauri || testingCtrl || !draftControllerUrl.trim()}
                  class="inline-flex shrink-0 items-center gap-1 rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[12px] text-ink hover:border-accent disabled:opacity-50 cursor-pointer"
                >
                  <Plug size={12.5} />
                  <span>{testingCtrl ? '测试中…' : '测试连接'}</span>
                </button>
              </div>
              <div class="flex items-center gap-2">
                <input
                  bind:value={draftControllerSecret}
                  type={showSecret ? 'text' : 'password'}
                  placeholder="Controller Secret（若未设密码留空即可）"
                  class="min-w-0 flex-1 rounded-lg border border-border bg-panel px-2.5 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent"
                />
                <button
                  type="button"
                  onclick={() => (showSecret = !showSecret)}
                  class="rounded-lg border border-border bg-panel p-1.5 text-ink-muted hover:text-ink cursor-pointer"
                  title={showSecret ? '隐藏密钥' : '显示密钥'}
                >
                  {#if showSecret}<EyeOff size={13.5} />{:else}<Eye size={13.5} />{/if}
                </button>
              </div>
              {#if ctrlTestMsg}
                <div class="flex items-center gap-1.5 text-[11.5px] {ctrlTestMsg.ok ? 'text-ok' : 'text-warn'}">
                  {#if ctrlTestMsg.ok}<CheckCircle2 size={13} />{:else}<AlertTriangle size={13} />{/if}
                  <span>{ctrlTestMsg.text}</span>
                </div>
              {/if}
            </div>

            <div class="space-y-2">
              <div class="text-[12px] font-medium text-ink">自定义通道补充（通常留空自动识别即可）</div>
              <div class="grid gap-2 sm:grid-cols-2">
                <label class="space-y-1 text-[11.5px]">
                  <span class="block text-ink-subtle">指定 TUN 网卡</span>
                  <select
                    bind:value={draftPinnedTun}
                    class="w-full rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[12px] text-ink"
                  >
                    <option value="">自动识别全部 TUN 网卡</option>
                    {#each status?.topology.availableTunAdapters ?? [] as ad (ad)}
                      <option value={ad}>{ad}</option>
                    {/each}
                  </select>
                </label>
                <label class="space-y-1 text-[11.5px]">
                  <span class="block text-ink-subtle">额外本地代理端口（逗号分隔）</span>
                  <input
                    bind:value={draftPortsText}
                    type="text"
                    placeholder="例如 7897, 10808"
                    class="w-full rounded-lg border border-border bg-panel px-2.5 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent"
                  />
                </label>
              </div>
              <label class="block space-y-1 text-[11.5px]">
                <span class="block text-ink-subtle">额外代理内核进程名（避免重复计入，逗号分隔）</span>
                <input
                  bind:value={draftProcsText}
                  type="text"
                  placeholder="例如 my-proxy-core.exe"
                  class="w-full rounded-lg border border-border bg-panel px-2.5 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent"
                />
              </label>
            </div>
          </div>

          <div class="flex flex-wrap items-center justify-between gap-3 border-t border-border/60 pt-3">
            <label class="flex items-center gap-2 text-[12px] text-ink cursor-pointer">
              <input type="checkbox" bind:checked={draftNotifyQuota} class="h-3.5 w-3.5 accent-accent" />
              <span>超出每日 / 每月梯子流量警戒线时发送系统托盘提醒（每个周期最多提醒一次）</span>
            </label>
            <button
              type="button"
              onclick={() => void saveAdvancedSettings()}
              disabled={!appStore.inTauri || saving}
              class="rounded-lg bg-accent px-4 py-1.5 text-[12.5px] font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
            >
              {saving ? '保存中…' : '保存配置'}
            </button>
          </div>
        </div>
      {/if}
    {/if}
  </section>

  {#if subView === 'nic'}
    <NetworkExtraPanels mode="traffic" />
  {:else}
    <!-- 4 Hero KPI Cards -->
    <section class="grid grid-cols-2 gap-3 xl:grid-cols-4">
      <!-- KPI 1: Live Proxy Rate -->
      <div class="rounded-xl border border-border bg-panel p-4 space-y-1.5">
        <div class="flex items-center justify-between text-[11.5px] text-ink-subtle">
          <span>实时梯子速率</span>
          <span class="font-mono text-[10.5px] text-ok">直连 {formatBytes(liveDirectRx + liveDirectTx)}/s</span>
        </div>
        <div class="font-mono text-[20px] font-semibold tracking-tight text-accent tabular-nums">
          {formatBytes(liveProxyRx + liveProxyTx)}/s
        </div>
        <div class="flex items-center gap-3 font-mono text-[11px] text-ink-muted tabular-nums">
          <span class="inline-flex items-center gap-0.5 text-accent">
            <ArrowDown size={11} />{formatBytes(liveProxyRx)}/s
          </span>
          <span class="inline-flex items-center gap-0.5 text-ok">
            <ArrowUp size={11} />{formatBytes(liveProxyTx)}/s
          </span>
        </div>
      </div>

      <!-- KPI 2: Today Proxy Consumption -->
      <div class="rounded-xl border border-border bg-panel p-4 space-y-1.5">
        <div class="flex items-center justify-between text-[11.5px] text-ink-subtle">
          <span>今日梯子消耗</span>
          {#if dailyQuotaBytes > 0}
            <span class="font-mono text-[10.5px] {dailyQuotaPct >= 90 ? 'text-warn font-semibold' : 'text-ink-muted'}">
              {dailyQuotaPct}% / {status?.config.dailyQuotaGb} GB
            </span>
          {/if}
        </div>
        <div class="font-mono text-[20px] font-semibold tracking-tight text-ink tabular-nums">
          {formatBytes(todayProxyTotal)}
        </div>
        {#if dailyQuotaBytes > 0}
          <div class="h-1.5 w-full overflow-hidden rounded-full bg-surface">
            <div
              class="h-full rounded-full transition-all {dailyQuotaPct >= 100 ? 'bg-danger' : dailyQuotaPct >= 80 ? 'bg-warn' : 'bg-accent'}"
              style="width:{dailyQuotaPct}%"
            ></div>
          </div>
        {:else}
          <div class="flex items-center gap-3 font-mono text-[11px] text-ink-muted tabular-nums">
            <span>↓ {formatBytes(todayProxyRx)}</span>
            <span>↑ {formatBytes(todayProxyTx)}</span>
          </div>
        {/if}
      </div>

      <!-- KPI 3: Month Proxy Consumption -->
      <div class="rounded-xl border border-border bg-panel p-4 space-y-1.5">
        <div class="flex items-center justify-between text-[11.5px] text-ink-subtle">
          <span>本月梯子累计</span>
          {#if monthlyQuotaBytes > 0}
            <span class="font-mono text-[10.5px] {monthlyQuotaPct >= 90 ? 'text-warn font-semibold' : 'text-ink-muted'}">
              {monthlyQuotaPct}% / {status?.config.monthlyQuotaGb} GB
            </span>
          {/if}
        </div>
        <div class="font-mono text-[20px] font-semibold tracking-tight text-ink tabular-nums">
          {formatBytes(monthProxyTotal)}
        </div>
        {#if monthlyQuotaBytes > 0}
          <div class="h-1.5 w-full overflow-hidden rounded-full bg-surface">
            <div
              class="h-full rounded-full transition-all {monthlyQuotaPct >= 100 ? 'bg-danger' : monthlyQuotaPct >= 80 ? 'bg-warn' : 'bg-accent'}"
              style="width:{monthlyQuotaPct}%"
            ></div>
          </div>
        {:else}
          <div class="text-[11px] text-ink-subtle">
            本月已记录 {status?.today.appCount ?? 0} 个活跃代理软件
          </div>
        {/if}
      </div>

      <!-- KPI 4: Top Consumer + Core Upstream Cross-Check -->
      <div class="rounded-xl border border-border bg-panel p-4 space-y-1.5">
        <div class="flex items-center justify-between text-[11.5px] text-ink-subtle">
          <span>当前时段最大消耗</span>
          {#if topProxyApp && totalProxyBytesForRange > 0}
            <span class="rounded bg-accent-soft px-1.5 py-0.5 font-mono text-[10px] font-semibold text-accent">
              {Math.round(((topProxyApp.proxyRx + topProxyApp.proxyTx) / totalProxyBytesForRange) * 100)}%
            </span>
          {/if}
        </div>
        {#if topProxyApp}
          <div class="truncate text-[17px] font-semibold text-ink" title={topProxyApp.appPath || topProxyApp.appName}>
            {topProxyApp.appName}
          </div>
          <div class="flex items-center justify-between gap-2 text-[11px] text-ink-muted">
            <span class="font-mono font-medium text-accent">{formatBytes(topProxyApp.proxyRx + topProxyApp.proxyTx)}</span>
            {#if !isSimple && todayCoreTotal > 0}
              <span class="truncate font-mono text-[10.5px] text-ink-subtle" title="代理内核今日实际经物理网卡出站流量参考">
                内核参考 {formatBytes(todayCoreTotal)}
              </span>
            {/if}
          </div>
        {:else}
          <div class="text-[15px] font-medium text-ink-subtle">暂无记录</div>
          <div class="text-[11px] text-ink-subtle">
            {effectiveRunning ? '等待软件产生代理流量…' : '开启上方监控即可开始统计'}
          </div>
        {/if}
      </div>
    </section>

    <!-- Live Rate Curve & Historical Trend Bar Chart -->
    <section class="grid gap-4 lg:grid-cols-2">
      <!-- Left: 90s Live Sparkline -->
      <div class="rounded-xl border border-border bg-panel p-4 space-y-2.5">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="text-[13px] font-semibold text-ink">实时梯子 / 直连速率曲线</div>
          <div class="flex items-center gap-3 text-[11px] text-ink-subtle">
            <span class="inline-flex items-center gap-1"><span class="h-2 w-2 rounded-full bg-accent"></span>梯子</span>
            <span class="inline-flex items-center gap-1"><span class="h-2 w-2 rounded-full bg-ok"></span>国内直连</span>
            <span class="font-mono">刻度 {formatBytes(Math.round(sparkMax))}/s</span>
          </div>
        </div>
        <div class="rounded-lg border border-border/70 bg-surface/40 px-2 py-1.5">
          <svg viewBox="0 0 360 84" class="h-24 w-full" preserveAspectRatio="none">
            <defs>
              <linearGradient id="wdProxyRateGrad" x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stop-color="#1094f8" stop-opacity="0.32" />
                <stop offset="100%" stop-color="#1094f8" stop-opacity="0.02" />
              </linearGradient>
            </defs>
            <line x1="0" y1="42" x2="360" y2="42" stroke="currentColor" stroke-opacity="0.08" stroke-dasharray="3 3" />
            {#if liveProxySeries.length >= 2}
              <polygon fill="url(#wdProxyRateGrad)" points={buildRateArea(liveProxySeries, sparkMax)} />
              <polyline
                fill="none"
                stroke="#1094f8"
                stroke-width="2"
                stroke-linejoin="round"
                points={buildRatePolyline(liveProxySeries, sparkMax)}
              />
            {/if}
            {#if liveDirectSeries.length >= 2}
              <polyline
                fill="none"
                stroke="#22c55e"
                stroke-width="1.5"
                stroke-opacity="0.75"
                stroke-linejoin="round"
                points={buildRatePolyline(liveDirectSeries, sparkMax)}
              />
            {/if}
          </svg>
        </div>
        <div class="flex items-center justify-between text-[11px] text-ink-subtle">
          <span>最近 90 秒 · 每 1.5 秒采样一次</span>
          {#if !isSimple}
            <span class="font-mono">代理内核实时出站 {formatBytes(liveCoreTotal)}/s</span>
          {/if}
        </div>
      </div>

      <!-- Right: Historical Period Bar Chart -->
      <div class="rounded-xl border border-border bg-panel p-4 space-y-2.5">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="text-[13px] font-semibold text-ink">
            历史流量趋势（{RANGE_OPTIONS.find((r) => r.id === range)?.label ?? '今日'}）
          </div>
          <div class="font-mono text-[11px] text-ink-muted">
            {#if activeHoverBucket}
              <span class="text-ink font-semibold">{activeHoverBucket.label}</span>
              · 梯子 <span class="text-accent">{formatBytes(activeHoverBucket.proxyRx + activeHoverBucket.proxyTx)}</span>
              · 直连 <span class="text-ok">{formatBytes(activeHoverBucket.directRx + activeHoverBucket.directTx)}</span>
            {:else}
              <span>梯子 {formatBytes(totalProxyBytesForRange)} · 直连 {formatBytes(totalDirectBytesForRange)}</span>
            {/if}
          </div>
        </div>
        <div class="rounded-lg border border-border/70 bg-surface/40 px-2.5 pt-2 pb-1.5">
          {#if historySeries.length === 0}
            <div class="flex h-24 items-center justify-center text-[12px] text-ink-subtle">
              该时段暂无历史统计记录
            </div>
          {:else}
            <div class="flex h-24 items-end gap-[3px]">
              {#each historySeries as b, idx (b.key)}
                {@const pTot = b.proxyRx + b.proxyTx}
                {@const dTot = b.directRx + b.directTx}
                {@const pH = pTot > 0 ? Math.max(4, Math.round((pTot / seriesMaxBytes) * 100)) : 0}
                {@const dH = dTot > 0 ? Math.max(3, Math.round((dTot / seriesMaxBytes) * 100)) : 0}
                <button
                  type="button"
                  onmouseenter={() => (hoverBucketIdx = idx)}
                  onmouseleave={() => (hoverBucketIdx = null)}
                  onfocus={() => (hoverBucketIdx = idx)}
                  aria-label={`${b.label}: 梯子 ${formatBytes(pTot)}, 直连 ${formatBytes(dTot)}`}
                  class="group relative flex h-full min-w-0 flex-1 items-end justify-center gap-[1px] rounded-t transition-colors cursor-pointer {hoverBucketIdx === idx ? 'bg-accent/10' : 'hover:bg-panel/40'}"
                >
                  <span
                    class="w-full max-w-[10px] rounded-t-[2px] bg-accent transition-all"
                    style="height:{pH}%"
                  ></span>
                  {#if dH > 0}
                    <span
                      class="w-[4px] rounded-t-[2px] bg-ok/55 transition-all"
                      style="height:{dH}%"
                    ></span>
                  {/if}
                </button>
              {/each}
            </div>
            <div class="mt-1 flex items-center justify-between font-mono text-[10px] text-ink-subtle">
              <span>{historySeries[0]?.label}</span>
              {#if historySeries.length >= 3}
                <span>{historySeries[Math.floor(historySeries.length / 2)]?.label}</span>
              {/if}
              <span>{historySeries[historySeries.length - 1]?.label}</span>
            </div>
          {/if}
        </div>
        <div class="flex items-center justify-between text-[11px] text-ink-subtle">
          <span>悬停柱条查看每个时段明细（数据本地持久化在 SQLite）</span>
          {#if report}
            <span class="font-mono">{report.fromDay === report.toDay ? report.fromDay : `${report.fromDay} ~ ${report.toDay}`}</span>
          {/if}
        </div>
      </div>
    </section>

    <!-- Optional Proxy Node Breakdown (Controller API Mode) -->
    {#if (status?.topNodes?.length ?? 0) > 0}
      <section class="rounded-xl border border-border bg-panel p-4 space-y-2.5">
        <div class="text-[13px] font-semibold text-ink">今日各代理节点消耗分布（控制器 API）</div>
        <div class="flex flex-wrap gap-2">
          {#each status!.topNodes as node (node.name)}
            <div class="inline-flex items-center gap-2 rounded-lg border border-border bg-surface/60 px-3 py-1.5 text-[12px]">
              <span class="font-medium text-ink">{node.name}</span>
              <span class="font-mono text-accent">{formatBytes(node.rx + node.tx)}</span>
            </div>
          {/each}
        </div>
      </section>
    {/if}

    <!-- Per-App Traffic Ranking Table -->
    <section class="rounded-xl border border-border bg-panel p-4 space-y-3.5">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="flex flex-wrap items-center gap-1.5">
          {#each RANGE_OPTIONS as opt (opt.id)}
            <button
              type="button"
              onclick={() => selectRange(opt.id)}
              class="rounded-lg border px-2.5 py-1 text-[12px] font-medium transition-colors cursor-pointer {range === opt.id
                ? 'border-accent bg-accent-soft text-accent'
                : 'border-border bg-surface text-ink-muted hover:text-ink'}"
            >
              {opt.label}
            </button>
          {/each}
        </div>

        <div class="flex flex-wrap items-center gap-2">
          <div class="relative">
            <Search size={12.5} class="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 text-ink-subtle" />
            <input
              bind:value={appQuery}
              type="text"
              placeholder="搜索软件名…"
              class="w-40 rounded-lg border border-border bg-surface py-1 pl-7 pr-2.5 text-[12px] text-ink outline-none focus:border-accent"
            />
          </div>

          <select
            bind:value={sortBy}
            class="rounded-lg border border-border bg-surface px-2.5 py-1 text-[12px] text-ink"
          >
            <option value="proxy">按梯子流量排序</option>
            <option value="live">按实时网速排序</option>
            <option value="direct">按国内直连排序</option>
          </select>

          <label class="flex items-center gap-1.5 text-[12px] text-ink-muted cursor-pointer">
            <input type="checkbox" bind:checked={onlyProxyApps} class="h-3.5 w-3.5 accent-accent" />
            <span>仅看走梯子</span>
          </label>

          <button
            type="button"
            onclick={exportCsv}
            title="导出当前排行榜为 CSV 表格"
            class="inline-flex items-center gap-1 rounded-lg border border-border bg-surface px-2.5 py-1 text-[12px] text-ink-muted hover:border-border-strong hover:text-ink cursor-pointer"
          >
            <Download size={12.5} />
            <span>导出 CSV</span>
          </button>

          <button
            type="button"
            onclick={() => void Promise.all([loadStatus(), loadReport(range)])}
            disabled={loadingStatus || loadingReport || !appStore.inTauri}
            class="inline-flex items-center gap-1 rounded-lg border border-border bg-surface px-2.5 py-1 text-[12px] text-ink-muted hover:text-ink cursor-pointer"
          >
            <RefreshCw size={12.5} class={loadingStatus || loadingReport ? 'animate-spin text-accent' : ''} />
            <span>刷新</span>
          </button>

          {#if confirmClear}
            <div class="inline-flex items-center gap-1.5 rounded-lg border border-danger/50 bg-danger/10 px-2 py-1 text-[11.5px]">
              <span class="text-danger font-medium">确认清空全部历史？</span>
              <button
                type="button"
                onclick={() => void clearHistory()}
                disabled={clearing}
                class="rounded bg-danger px-2 py-0.5 text-[11px] font-medium text-white cursor-pointer"
              >
                确认
              </button>
              <button
                type="button"
                onclick={() => (confirmClear = false)}
                class="rounded border border-border bg-panel px-2 py-0.5 text-[11px] text-ink cursor-pointer"
              >
                取消
              </button>
            </div>
          {:else}
            <button
              type="button"
              onclick={() => (confirmClear = true)}
              disabled={!appStore.inTauri}
              title="清空所有历史记录"
              class="inline-flex items-center gap-1 rounded-lg border border-border bg-surface px-2 py-1 text-[12px] text-ink-subtle hover:border-danger/40 hover:text-danger cursor-pointer"
            >
              <Trash2 size={12.5} />
            </button>
          {/if}
        </div>
      </div>

      <!-- Apps Table -->
      {#if displayedApps.length === 0}
        <div class="rounded-xl border border-dashed border-border py-12 text-center space-y-1.5">
          <div class="text-[13.5px] font-medium text-ink-muted">
            {effectiveRunning
              ? '该时段内暂未捕获到符合条件的软件流量'
              : '尚未记录到梯子流量数据'}
          </div>
          <div class="text-[12px] text-ink-subtle">
            {effectiveRunning
              ? '打开浏览器或联网软件访问海外站点后，排行榜会在 1–2 秒内实时出现。'
              : '点击右上角「开启梯子流量监控」后，即使关闭窗口缩小到托盘也会持续低占用记录。'}
          </div>
        </div>
      {:else}
        <div class="overflow-x-auto rounded-lg border border-border">
          <table class="w-full text-left text-[12px]">
            <thead class="border-b border-border bg-surface/75 text-[11px] text-ink-subtle">
              <tr>
                <th class="px-3 py-2 font-medium whitespace-nowrap w-10">#</th>
                <th class="px-3 py-2 font-medium whitespace-nowrap">软件 / 进程</th>
                <th class="px-3 py-2 font-medium whitespace-nowrap w-44">梯子流量占比</th>
                <th class="px-3 py-2 font-medium whitespace-nowrap text-right">走梯子流量（↓ / ↑）</th>
                <th class="px-3 py-2 font-medium whitespace-nowrap text-right">实时梯子网速</th>
                <th class="px-3 py-2 font-medium whitespace-nowrap text-right">国内 / 直连</th>
                <th class="px-3 py-2 font-medium whitespace-nowrap text-right w-14">位置</th>
              </tr>
            </thead>
            <tbody class="divide-y divide-border/70">
              {#each displayedApps as app, idx (app.appKey)}
                {@const pTotal = app.proxyRx + app.proxyTx}
                {@const dTotal = app.directRx + app.directTx}
                {@const liveBps = app.liveProxyRxBps + app.liveProxyTxBps}
                {@const sharePct = totalProxyBytesForRange > 0 ? Math.min(100, (pTotal / totalProxyBytesForRange) * 100) : 0}
                <tr class="transition-colors hover:bg-surface/45">
                  <td class="px-3 py-2.5 font-mono text-[11px] {idx === 0 ? 'font-bold text-warn' : idx < 3 ? 'font-semibold text-accent' : 'text-ink-subtle'}">
                    {idx + 1}
                  </td>
                  <td class="px-3 py-2.5">
                    <div class="flex items-center gap-2 min-w-0">
                      <span
                        class="h-2 w-2 shrink-0 rounded-full {liveBps > 0 ? 'bg-ok animate-pulse' : app.activeConns > 0 ? 'bg-accent/70' : 'bg-border-strong'}"
                      ></span>
                      <div class="min-w-0">
                        <div class="flex flex-wrap items-center gap-1.5">
                          <span class="truncate font-medium text-ink">{app.appName}</span>
                          {#if app.activeConns > 0}
                            <span class="rounded bg-surface px-1.5 py-[1px] font-mono text-[10px] text-ink-subtle ring-1 ring-border">
                              {app.activeConns} 连接
                            </span>
                          {/if}
                          {#each app.topNodes.slice(0, 2) as nd (nd)}
                            <span class="rounded bg-accent-soft px-1.5 py-[1px] text-[10px] text-accent">
                              {nd}
                            </span>
                          {/each}
                        </div>
                        {#if !isSimple && app.appPath}
                          <div class="max-w-[300px] truncate font-mono text-[10.5px] text-ink-subtle" title={app.appPath}>
                            {app.appPath}
                          </div>
                        {/if}
                      </div>
                    </div>
                  </td>
                  <td class="px-3 py-2.5">
                    <div class="flex items-center gap-2">
                      <div class="h-2 flex-1 overflow-hidden rounded-full bg-surface">
                        <div
                          class="h-full rounded-full {idx === 0 ? 'bg-accent' : 'bg-accent/75'}"
                          style="width:{pTotal > 0 ? Math.max(2, sharePct) : 0}%"
                        ></div>
                      </div>
                      <span class="w-11 shrink-0 text-right font-mono text-[11px] text-ink-muted tabular-nums">
                        {sharePct >= 0.1 ? `${sharePct.toFixed(1)}%` : pTotal > 0 ? '<0.1%' : '0%'}
                      </span>
                    </div>
                  </td>
                  <td class="px-3 py-2.5 text-right font-mono tabular-nums">
                    <div class="font-semibold {pTotal > 0 ? 'text-ink' : 'text-ink-subtle'}">
                      {formatBytes(pTotal)}
                    </div>
                    {#if pTotal > 0}
                      <div class="text-[10.5px] text-ink-subtle">
                        ↓ {formatBytes(app.proxyRx)} · ↑ {formatBytes(app.proxyTx)}
                      </div>
                    {/if}
                  </td>
                  <td class="px-3 py-2.5 text-right font-mono tabular-nums">
                    {#if liveBps > 0}
                      <span class="font-semibold text-accent">{formatBytes(liveBps)}/s</span>
                    {:else}
                      <span class="text-ink-subtle">—</span>
                    {/if}
                  </td>
                  <td class="px-3 py-2.5 text-right font-mono text-ink-muted tabular-nums">
                    {dTotal > 0 ? formatBytes(dTotal) : '—'}
                  </td>
                  <td class="px-3 py-2.5 text-right">
                    {#if app.appPath}
                      <button
                        type="button"
                        onclick={() => void revealApp(app.appPath)}
                        title="在资源管理器中打开所在文件夹"
                        class="rounded-md border border-border bg-surface p-1 text-ink-muted hover:border-accent hover:text-accent cursor-pointer"
                      >
                        <FolderOpen size={12.5} />
                      </button>
                    {:else}
                      <span class="text-ink-subtle">—</span>
                    {/if}
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    </section>
  {/if}
</div>
