<script lang="ts">
  import { onMount } from 'svelte';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import {
    ArrowLeft,
    ArrowRight,
    ArrowUpRight,
    Briefcase,
    Check,
    ChevronDown,
    ChevronRight,
    Coffee,
    Cpu,
    ExternalLink,
    Gamepad2,
    Gauge,
    AppWindow,
    Brush,
    MousePointer2,
    Activity,
    Globe,
    History,
    Layers,
    LayoutGrid,
    Leaf,
    MemoryStick,
    Monitor,
    Moon,
    Orbit,
    Plus,
    RefreshCw,
    ShieldCheck,
    Star,
    Trash2,
    X,
    Zap,
  } from 'lucide-svelte';
  import FeatureIcon from '../components/FeatureIcon.svelte';
  import ModuleIcon from '../components/ModuleIcon.svelte';
  import DashboardWidgetModal from '../components/panels/DashboardWidgetModal.svelte';
  import DashboardWidgetsSection, {
    type WidgetGalleryTab,
  } from '../components/panels/DashboardWidgetsSection.svelte';
  import HealthCheckPanel from '../components/panels/HealthCheckPanel.svelte';
  import WeatherAdd from '../components/panels/WeatherAdd.svelte';
  import { api, formatApiError } from '../lib/api';
  import { formatBytes, formatUptime } from '../lib/format';
  import { getHubAllFeatures, PRIMARY_HUBS } from '../lib/navigation';
  import { appStore } from '../lib/stores/app.svelte';
  import { taskStore } from '../lib/stores/tasks.svelte';
  import { normalizeDriveLabel, portal } from '../lib/widgets';
  import type {
    CpuGuardConfig,
    DashboardExtra,
    FloatBallConfig,
    FloatBallStatus,
    IpGuardConfig,
    KeepAwakeMode,
    MemoryGuardConfig,
    NativeToolId,
    SceneProfile,
  } from '../lib/types';

  const shortcuts = [
    { title: '网络测速', route: 'network', tab: 'speed', icon: Gauge, tone: '#278aff' },
    { title: '缓存清理', route: 'hardware', tab: 'caches', icon: Brush, tone: '#16b89a' },
    { title: '显示与声音', route: 'display', tab: 'main', icon: Monitor, tone: '#9371ff' },
    { title: '应用管理', route: 'software', tab: 'cleanup', icon: AppWindow, tone: '#f38b3b' },
    { title: '右键菜单', route: 'system', tab: 'context', icon: MousePointer2, tone: '#459bc9' },
  ] as const;

  let extra = $state<DashboardExtra | null>(null);
  let loadingExtra = $state(false);
  let createOpen = $state(false);
  let pendingDeleteScene = $state<SceneProfile | null>(null);
  let modulesExpanded = $state(false);
  let trimmingMem = $state(false);
  let widgetGalleryOpen = $state(false);
  let widgetGalleryTab = $state<WidgetGalleryTab>('external');
  let widgetGalleryAddTool = $state(false);
  let widgetEditMode = $state(false);

  function openWidgetGallery(tab: WidgetGalleryTab = 'external', openAddTool = false) {
    widgetGalleryTab = tab;
    widgetGalleryAddTool = openAddTool;
    widgetGalleryOpen = true;
  }

  // Live guard states for Control Center quick toggles (local state only, zero outbound probes)
  let ipCfg = $state<IpGuardConfig | null>(null);
  let memCfg = $state<MemoryGuardConfig | null>(null);
  let cpuCfg = $state<CpuGuardConfig | null>(null);
  let ballStatus = $state<FloatBallStatus | null>(null);
  let guardBusy = $state<'ip' | 'mem' | 'cpu' | 'ball' | null>(null);

  // Selected fixed drive index for storage card when >1 disk
  let diskIdx = $state(0);

  // Real-sample trend buffers (seeded from live samples / refreshes, never fabricated)
  let ramSeries = $state<number[]>([]);
  let cpuSeries = $state<number[]>([]);

  $effect(() => {
    void appStore.tabRequestNonce;
    const req = appStore.consumeTabFor('overview');
    if (req === 'health') taskStore.healthOpen = true;
    else if (req === 'home') taskStore.healthOpen = false;
  });

  // Append real cpuTick readings when Smart CPU Guard is active
  let lastCpuTickTs = 0;
  $effect(() => {
    const ctk = appStore.cpuTick;
    if (!ctk || !ctk.running) return;
    const ts = ctk.current.tsMs;
    if (ts && ts !== lastCpuTickTs) {
      lastCpuTickTs = ts;
      cpuSeries = [...cpuSeries, ctk.current.cpuPercent].slice(-20);
    }
  });

  // Append real memTick readings to the trend buffer as they arrive
  let lastTickTs = 0;
  $effect(() => {
    const tk = appStore.memTick;
    if (!tk) return;
    const ts = tk.current.tsMs;
    if (ts && ts !== lastTickTs) {
      lastTickTs = ts;
      const nextRam = [...ramSeries, tk.current.loadPercent].slice(-20);
      ramSeries = nextRam;
      if (!appStore.cpuTick?.running && extra) {
        cpuSeries = [...cpuSeries, extra.telemetry.cpuUsagePercent].slice(-20);
      }
    }
  });

  let newName = $state('');
  let newDesc = $state('');
  let newPowerPlan = $state<string>('balanced');
  let newKeepAwake = $state<string>('off');
  let newVideoMins = $state<string>('10');
  let newSleepMins = $state<string>('30');
  let newWinTheme = $state<string>('');

  let isSimple = $derived(appStore.settings.uiMode === 'simple');
  let isDark = $derived(appStore.resolvedTheme === 'dark');
  let isWarm = $derived(isDark && appStore.settings.glassTint === 'warm');
  let ov = $derived(appStore.overview);
  let dashLayout = $derived(appStore.dashboardLayout);
  let visibleSections = $derived(
    dashLayout.sectionOrder.filter((id) => !dashLayout.hiddenSections.includes(id)),
  );
  let widgetsSectionVisible = $derived(!dashLayout.hiddenSections.includes('widgets'));
  let hasAllExtToolsWidget = $derived(
    widgetsSectionVisible &&
      dashLayout.widgets.some((w) => w.kind === 'ext_tools_group' && w.target === ''),
  );
  let hasFavoritesWidget = $derived(
    widgetsSectionVisible && dashLayout.widgets.some((w) => w.kind === 'favorites_grid'),
  );
  let hasAnyRenderedMainSection = $derived(
    visibleSections.some(
      (id) =>
        id !== 'widgets' &&
        (id !== 'recent' ||
          appStore.history.length > 0 ||
          (appStore.externalTools.length > 0 && !hasAllExtToolsWidget)),
    ) ||
      (widgetsSectionVisible && (dashLayout.widgets.length > 0 || widgetEditMode)),
  );

  let liveRamPct = $derived(
    appStore.memTick?.current.loadPercent ?? ov?.memoryLoadPercent ?? null,
  );
  let liveRamUsed = $derived(appStore.memTick?.current.usedBytes ?? ov?.memoryUsedBytes ?? null);
  let liveRamTotal = $derived(appStore.memTick?.current.totalBytes ?? ov?.memoryTotalBytes ?? null);
  let liveCpuPct = $derived(
    appStore.cpuTick?.running
      ? appStore.cpuTick.current.cpuPercent
      : (extra?.telemetry.cpuUsagePercent ?? null),
  );

  let ipSnap = $derived(appStore.ipTick?.snapshot ?? null);
  let ipEnabled = $derived(ipCfg?.enabled ?? appStore.ipTick?.running ?? false);
  let memEnabled = $derived(
    memCfg?.monitorEnabled ?? appStore.memTick?.monitorEnabled ?? false,
  );
  let memThreshold = $derived(
    memCfg?.thresholdPercent ?? appStore.memTick?.thresholdPercent ?? 80,
  );
  let cpuEnabled = $derived(
    appStore.cpuCfg?.enabled ?? cpuCfg?.enabled ?? appStore.cpuTick?.running ?? false,
  );
  let cpuEngaged = $derived(appStore.cpuTick?.engaged ?? false);
  let cpuTrigger = $derived(appStore.cpuCfg?.triggerCpuPercent ?? cpuCfg?.triggerCpuPercent ?? 80);
  let cpuReserve = $derived(appStore.cpuCfg?.reserveCores ?? cpuCfg?.reserveCores ?? 4);
  let ballEnabled = $derived(ballStatus?.config.enabled ?? false);
  let ballEffScale = $derived.by(() => {
    const eff = ballStatus?.telemetry.effectiveScalePercent;
    if (eff && eff > 0) return `${(eff / 100).toFixed(2)}×`;
    const pct = ballStatus?.config.scalePercent ?? 100;
    return `${(pct / 100).toFixed(2)}×`;
  });

  let splitState = $derived.by(() => {
    if (!ipSnap) return null;
    if (ipSnap.cnIp && ipSnap.publicIp) {
      return ipSnap.cnIp === ipSnap.publicIp ? '同出口' : '分流中';
    }
    if (ipSnap.cnIp || ipSnap.publicIp) return '在线';
    return null;
  });

  let activeDisk = $derived.by(() => {
    const list = extra?.telemetry.disks ?? [];
    if (list.length === 0) return null;
    return list[Math.min(diskIdx, list.length - 1)];
  });

  function maskIpText(ip: string | null | undefined): string {
    if (!ip) return '未检测';
    if (!ipCfg?.maskIpInUi) return ip;
    const parts = ip.split('.');
    return parts.length === 4 ? `${parts[0]}.${parts[1]}.*.*` : ip;
  }

  function buildSmoothPath(raw: number[], fallback: number | null, h: number) {
    const w = 600;
    let arr = raw.length >= 2 ? raw : fallback !== null ? [fallback, fallback] : [];
    if (arr.length === 0) return null;
    if (arr.length < 6) {
      // Pad left with earliest real value so initial baseline renders cleanly without inventing variation
      const pad = Array(6 - arr.length).fill(arr[0]);
      arr = [...pad, ...arr];
    }
    const pts = arr.map((v, i) => {
      const clamped = Math.max(0, Math.min(100, v));
      return [(i / (arr.length - 1)) * w, h - 6 - (clamped / 100) * (h - 14)];
    });
    let line = `M ${pts[0][0].toFixed(1)} ${pts[0][1].toFixed(1)}`;
    for (let i = 0; i < pts.length - 1; i++) {
      const [x0, y0] = pts[i];
      const [x1, y1] = pts[i + 1];
      const mx = (x0 + x1) / 2;
      line += ` C ${mx.toFixed(1)} ${y0.toFixed(1)}, ${mx.toFixed(1)} ${y1.toFixed(1)}, ${x1.toFixed(1)} ${y1.toFixed(1)}`;
    }
    const lastY = pts[pts.length - 1][1];
    return {
      line,
      area: `${line} L ${w} ${h} L 0 ${h} Z`,
      yPct: ((lastY / h) * 100).toFixed(2),
    };
  }

  let ramChart = $derived(buildSmoothPath(ramSeries, liveRamPct, 74));
  let cpuChart = $derived(buildSmoothPath(cpuSeries, liveCpuPct, 74));
  let ramStroke = $derived(
    isWarm ? '#e8926a' : isDark ? '#3898ff' : '#0071e3',
  );
  let cpuStroke = $derived(isDark ? '#30d158' : '#34c759');
  let chartGrid = $derived(isDark ? 'rgba(255,255,255,0.068)' : 'rgba(15,23,42,0.065)');

  const awakeOptions: { id: KeepAwakeMode; simpleLabel: string; label: string; desc: string }[] = [
    { id: 'off', simpleLabel: '正常睡眠', label: '关闭', desc: '按系统设定自动息屏与睡眠' },
    { id: 'system_only', simpleLabel: '主机不眠（可息屏）', label: '仅保持唤醒', desc: '适合远程连接或挂机下载' },
    { id: 'system_and_display', simpleLabel: '屏幕常亮', label: '系统与屏幕常亮', desc: '演示/阅读期间不锁屏' },
  ];

  const quickTools: { id: NativeToolId; label: string; desc: string; cmd: string }[] = [
    { id: 'power_options', label: '电源选项', desc: '旧版控制面板电源', cmd: 'powercfg.cpl' },
    { id: 'task_scheduler', label: '任务计划', desc: '系统定时任务', cmd: 'taskschd.msc' },
    { id: 'services', label: '服务管理', desc: 'Windows 后台服务', cmd: 'services.msc' },
    { id: 'device_manager', label: '设备管理', desc: '驱动与硬件状态', cmd: 'devmgmt.msc' },
    { id: 'network_adapters', label: '网络连接', desc: '有线/无线网卡列表', cmd: 'ncpa.cpl' },
    { id: 'environment_variables', label: '环境变量', desc: 'PATH 与系统变量', cmd: 'sysdm.cpl' },
    { id: 'group_policy', label: '组策略', desc: '高级系统策略', cmd: 'gpedit.msc' },
    { id: 'registry_editor', label: '注册表', desc: '底层系统配置', cmd: 'regedit.exe' },
  ];

  function sceneColor(icon: string): { solid: string; soft: string } {
    if (isWarm) return { solid: '#d97b52', soft: 'rgba(232,146,106,0.16)' };
    switch (icon) {
      case 'briefcase':
        return { solid: '#0071e3', soft: 'rgba(0,113,227,0.13)' };
      case 'gamepad':
        return { solid: '#7c5cff', soft: 'rgba(124,92,255,0.14)' };
      case 'monitor':
        return { solid: '#0ea5a4', soft: 'rgba(14,165,164,0.14)' };
      case 'moon':
        return { solid: '#6366f1', soft: 'rgba(99,102,241,0.14)' };
      case 'leaf':
        return { solid: '#22a055', soft: 'rgba(34,160,85,0.13)' };
      default:
        return { solid: '#3898ff', soft: 'rgba(56,152,255,0.14)' };
    }
  }

  function compactSceneMeta(p: SceneProfile): string {
    const parts: string[] = [];
    if (p.powerPlan === 'balanced') parts.push('平衡');
    else if (p.powerPlan === 'high') parts.push('高性能');
    else if (p.powerPlan === 'saver') parts.push('节能');
    if (p.keepAwake === 'system_and_display') parts.push('常亮');
    else if (p.keepAwake === 'system_only') parts.push('不休眠');
    else if (p.videoIdleSecs !== null) {
      parts.push(p.videoIdleSecs === 0 ? '不息屏' : `${Math.round(p.videoIdleSecs / 60)}m 息屏`);
    }
    return parts.length > 0 ? parts.join(' · ') : p.badge || p.description;
  }

  async function refreshAll(force = false) {
    if (!appStore.inTauri) return;
    loadingExtra = true;
    try {
      const [_, ex] = await Promise.all([
        appStore.refreshOverview(force),
        api.getDashboardExtra(force),
      ]);
      extra = ex;
      const rPct = appStore.memTick?.current.loadPercent ?? appStore.overview?.memoryLoadPercent;
      if (typeof rPct === 'number') {
        ramSeries = [...ramSeries, rPct].slice(-20);
      }
      cpuSeries = [...cpuSeries, ex.telemetry.cpuUsagePercent].slice(-20);
    } catch (err) {
      appStore.pushToast('warn', `读取实时状态失败：${formatApiError(err)}`);
    } finally {
      loadingExtra = false;
    }
  }

  async function loadGuardStates() {
    if (!appStore.inTauri) return;
    const [ipRes, memRes, cpuRes, ballRes] = await Promise.allSettled([
      api.getIpGuardStatus(),
      api.getMemoryGuardStatus(),
      api.getCpuGuardStatus(),
      api.getFloatBallStatus(),
    ]);
    if (ipRes.status === 'fulfilled') {
      ipCfg = ipRes.value.config;
    }
    if (memRes.status === 'fulfilled') {
      memCfg = memRes.value.config;
      if (memRes.value.samples && memRes.value.samples.length > 1) {
        ramSeries = memRes.value.samples.slice(-20).map((s) => s.loadPercent);
      }
    }
    if (cpuRes.status === 'fulfilled') {
      cpuCfg = cpuRes.value.config;
      appStore.cpuCfg = cpuRes.value.config;
      if (cpuRes.value.samples && cpuRes.value.samples.length > 1) {
        cpuSeries = cpuRes.value.samples.slice(-20).map((s) => s.cpuPercent);
      }
    }
    if (ballRes.status === 'fulfilled') {
      ballStatus = ballRes.value;
    }
  }

  async function toggleIpGuard() {
    if (!appStore.inTauri || guardBusy) return;
    guardBusy = 'ip';
    try {
      const base = ipCfg ?? (await api.getIpGuardStatus()).config;
      const res = await api.saveIpGuardConfig({ ...base, enabled: !base.enabled });
      ipCfg = res.config;
      appStore.ipTick = {
        running: res.running,
        nextCheckInSecs: res.nextCheckInSecs,
        snapshot: res.snapshot,
        totalChanges: res.totalChanges,
        newEvents: [],
      };
      appStore.pushToast(
        'info',
        res.config.enabled ? 'IP 双通道监控已开启' : 'IP 监控已暂停（零外网请求）',
      );
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      guardBusy = null;
    }
  }

  async function toggleMemGuard() {
    if (!appStore.inTauri || guardBusy) return;
    guardBusy = 'mem';
    try {
      const base = memCfg ?? (await api.getMemoryGuardStatus()).config;
      const res = await api.saveMemoryGuardConfig({
        ...base,
        monitorEnabled: !base.monitorEnabled,
      });
      memCfg = res.config;
      appStore.pushToast(
        'info',
        res.config.monitorEnabled ? '连续内存守护已开启' : '连续内存守护已暂停',
      );
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      guardBusy = null;
    }
  }

  async function toggleCpuGuard() {
    if (!appStore.inTauri || guardBusy) return;
    guardBusy = 'cpu';
    try {
      const base = cpuCfg ?? appStore.cpuCfg ?? (await api.getCpuGuardStatus()).config;
      const res = await api.saveCpuGuardConfig({ ...base, enabled: !base.enabled });
      cpuCfg = res.config;
      appStore.cpuCfg = res.config;
      appStore.cpuTick = {
        running: res.running,
        engaged: res.engaged,
        aboveSustainSecs: res.aboveSustainSecs,
        activeThrottledPids: res.activeThrottledPids,
        skippedElevatedPids: res.skippedElevatedPids,
        activeGroups: res.activeGroups,
        totalInterventions: res.totalInterventions,
        current: res.current,
        newEvent: null,
      };
      appStore.pushToast(
        'info',
        res.config.enabled
          ? `CPU 防卡顿守护已开启（≥${res.config.triggerCpuPercent}% 自动留 ${res.config.reserveCores} 核）`
          : 'CPU 防卡顿守护已暂停，已恢复受控进程',
      );
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      guardBusy = null;
    }
  }

  async function toggleFloatBall() {
    if (!appStore.inTauri || guardBusy) return;
    guardBusy = 'ball';
    try {
      const cur = ballStatus ?? (await api.getFloatBallStatus());
      const res = await api.saveFloatBallConfig({
        ...cur.config,
        enabled: !cur.config.enabled,
      });
      ballStatus = res;
      appStore.pushToast(
        'info',
        res.config.enabled ? '桌面悬浮球已显示' : '桌面悬浮球已隐藏',
      );
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      guardBusy = null;
    }
  }

  async function quickTrimMemory() {
    if (!appStore.inTauri || trimmingMem || appStore.busyLabel) return;
    trimmingMem = true;
    try {
      const res = await api.executeAction('hardware.memory.optimize', { mode: 'working_set' });
      await appStore.refreshOverview(true);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      trimmingMem = false;
    }
  }

  async function applyScene(p: SceneProfile) {
    if (!appStore.inTauri || appStore.busyLabel) return;
    appStore.busyLabel = `正在切换至「${p.name}」场景…`;
    try {
      const res = await api.executeAction('profile.apply', { id: p.id });
      await Promise.all([refreshAll(true), appStore.refreshElevation()]);
      appStore.pushToast(
        res.status === 'noop' ? 'info' : 'ok',
        res.status === 'noop' ? res.message : `${res.message}（可一键撤销）`,
      );
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function saveCustomScene() {
    if (!newName.trim()) {
      appStore.pushToast('warn', '请填写场景名称');
      return;
    }
    appStore.busyLabel = `正在保存场景「${newName.trim()}」…`;
    try {
      const res = await api.executeAction('profile.save', {
        name: newName.trim(),
        description: newDesc.trim() || '自定义一键快捷场景组合',
        powerPlan: newPowerPlan || null,
        keepAwake: newKeepAwake || null,
        videoIdleSecs: newVideoMins === '' ? null : Math.max(0, Number(newVideoMins) || 0) * 60,
        standbyIdleSecs: newSleepMins === '' ? null : Math.max(0, Number(newSleepMins) || 0) * 60,
        windowsTheme: newWinTheme || null,
      });
      createOpen = false;
      newName = '';
      newDesc = '';
      await refreshAll(true);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function confirmDeleteCustomScene() {
    const p = pendingDeleteScene;
    pendingDeleteScene = null;
    if (!p) return;
    appStore.busyLabel = `正在删除场景「${p.name}」…`;
    try {
      const res = await api.executeAction('profile.delete', { id: p.id });
      await refreshAll(true);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  function planHintLabel(p: string | null): string {
    if (p === 'balanced') return '平衡';
    if (p === 'high') return '高性能';
    if (p === 'saver') return '节能';
    return p ? '自定义' : '';
  }

  onMount(() => {
    let disposed = false;
    void Promise.all([refreshAll(), loadGuardStates()]);
    let unBall: UnlistenFn | null = null;
    let unIp: UnlistenFn | null = null;
    let unMem: UnlistenFn | null = null;
    let unScene: UnlistenFn | null = null;
    if (appStore.inTauri) {
      void listen<FloatBallConfig>('windeck://float-ball-config', (e) => {
        if (ballStatus && e.payload) {
          ballStatus = { ...ballStatus, config: e.payload };
        }
      }).then((fn) => {
        if (disposed) fn();
        else unBall = fn;
      });
      void listen<IpGuardConfig>('windeck://ip-config', (e) => {
        if (e.payload) ipCfg = e.payload;
      }).then((fn) => {
        if (disposed) fn();
        else unIp = fn;
      });
      void listen<MemoryGuardConfig>('windeck://mem-config', (e) => {
        if (e.payload) memCfg = e.payload;
      }).then((fn) => {
        if (disposed) fn();
        else unMem = fn;
      });
      void listen<string>('windeck://scene-applied', () => {
        void refreshAll(true);
      }).then((fn) => {
        if (disposed) fn();
        else unScene = fn;
      });
    }
    return () => {
      disposed = true;
      if (unBall) unBall();
      if (unIp) unIp();
      if (unMem) unMem();
      if (unScene) unScene();
    };
  });
</script>

<div class="mx-auto max-w-[1200px] space-y-6" data-qs-busy={widgetGalleryOpen || widgetEditMode ? true : undefined}>
  <div class="flex flex-wrap items-center justify-between gap-4">
    <div class="min-w-0">
      <div class="flex flex-wrap items-center gap-x-3 gap-y-1">
        <h2 class="text-[29px] font-semibold leading-tight tracking-[-0.025em] text-ink">
          总览与场景
        </h2>
        {#if appStore.decoration}
          <span class="wd-season-name" data-no-i18n>
            {appStore.settings.language === 'en-US' ? appStore.decoration.en : appStore.decoration.zh}
          </span>
        {/if}
      </div>
      <div class="mt-1.5 flex flex-wrap items-center gap-x-2 gap-y-1 text-[12px] text-ink-muted">
        <span class="inline-flex h-2 w-2 rounded-full {ov ? 'bg-ok' : 'bg-ink-subtle'}"></span>
        {#if ov}
          {#if isSimple}
            <span class="font-mono text-ink/90">{ov.computerName}</span>
            <span>已开机 {formatUptime(ov.uptimeSecs)}</span>
            {#if appStore.elevation.isSelfElevated}
              <span>· 管理员权限</span>
            {/if}
          {:else}
            <span class="font-mono text-ink/90">{ov.computerName}</span>
            <span>· {ov.osProductName} {ov.osDisplayVersion} (Build {ov.osBuild})</span>
            <span>· {ov.boardVendor} {ov.boardProduct}</span>
          {/if}
        {:else}
          <span>{appStore.inTauri ? '正在连接本地引擎…' : '预览模式 · 未连接本地 Rust 引擎'}</span>
        {/if}
      </div>
    </div>

    <div class="dash-actions flex flex-wrap items-center gap-2">
      {#if !isSimple}
        <button
          type="button"
          onclick={() => void appStore.pingElevation()}
          disabled={!appStore.inTauri || !!appStore.busyLabel}
          class="inline-flex h-8 items-center gap-1.5 rounded-full border border-border-strong bg-panel-alt px-3 text-[12px] font-medium text-ink hover:bg-panel disabled:opacity-45 cursor-pointer"
        >
          <ShieldCheck size={13} class="text-accent" />
          <span>验证 UAC</span>
        </button>
      {/if}
      <button
        type="button"
        onclick={() => void refreshAll(true)}
        disabled={loadingExtra || !appStore.inTauri}
        title="手动刷新一次硬件状态（平时零后台轮询）"
        class="refresh-icon inline-flex h-8 w-8 items-center justify-center rounded-full border border-border-strong bg-panel-alt text-ink-muted hover:bg-panel hover:text-ink disabled:opacity-45 cursor-pointer"
      >
        <RefreshCw size={13} class={loadingExtra ? 'animate-spin text-accent' : ''} />
      </button>
      <button
        type="button"
        onclick={() => openWidgetGallery('external')}
        title="添加自定义组件卡片或调整首页区块顺序"
        class="inline-flex h-8 items-center gap-1.5 rounded-full border px-3 text-[12px] font-medium cursor-pointer {widgetEditMode
          ? 'border-accent/60 bg-accent-soft text-accent'
          : 'border-border-strong bg-panel-alt text-ink hover:bg-panel'}"
      >
        <LayoutGrid size={13} class={dashLayout.widgets.length > 0 ? 'text-accent' : ''} />
        <span>自定义</span>
        {#if dashLayout.widgets.length > 0}
          <span class="rounded-full bg-accent-soft px-1.5 py-[0.5px] font-mono text-[10px] text-accent">
            {dashLayout.widgets.length}
          </span>
        {/if}
      </button>
      <button
        type="button"
        onclick={() => (taskStore.healthOpen = !taskStore.healthOpen)}
        disabled={!appStore.inTauri}
        class="wd-btn-glass-pri inline-flex h-8 items-center gap-1.5 rounded-full px-4 text-[12.5px] font-medium hover:opacity-92 disabled:opacity-45 cursor-pointer"
      >
        <Activity size={15} />
        {#if taskStore.healthStatus.running}
          <span class="inline-block h-1.5 w-1.5 animate-pulse rounded-full bg-white"></span>
          <span>
            {taskStore.healthOpen
              ? `收起体检 (${taskStore.healthStatus.completedSteps}/${taskStore.healthStatus.totalSteps || 6})`
              : `体检中 ${taskStore.healthStatus.completedSteps}/${taskStore.healthStatus.totalSteps || 6}`}
          </span>
        {:else if taskStore.healthOpen}
          <span>收起体检</span>
        {:else if taskStore.healthStatus.report}
          <span>查看体检报告</span>
        {:else}
          <span>开始体检</span>
        {/if}
      </button>
    </div>
  </div>

  {#if taskStore.healthOpen}
    <HealthCheckPanel />
  {/if}

  {#if appStore.weatherIntro && widgetsSectionVisible && !widgetGalleryOpen && !widgetEditMode && !dashLayout.widgets.some(w => w.kind === 'weather')}
    <WeatherAdd intro />
  {/if}

  {#snippet secTelemetry()}
  <div class="telemetry grid gap-4">
    <!-- Left 6 cols: Performance & Memory Waveform -->
    <div class="wd-glass-card rounded-2xl p-4 sm:px-[18px] sm:pt-4 sm:pb-3.5 lg:col-span-6 flex flex-col justify-between">
      <div>
        <div class="flex items-center justify-between gap-2">
          <div class="flex min-w-0 items-baseline gap-2">
            <span class="text-[13px] font-semibold text-ink">性能与内存</span>
            <span class="truncate font-mono text-[11px] text-ink-subtle">
              {#if extra && liveRamTotal}
                {extra.telemetry.logicalCores} 线程 · {formatBytes(liveRamTotal)}
              {:else}
                实时遥测
              {/if}
            </span>
          </div>
          <button
            type="button"
            onclick={() => void quickTrimMemory()}
            disabled={!appStore.inTauri || trimmingMem || !!appStore.busyLabel}
            class="shrink-0 rounded-full border border-border bg-panel-alt px-2.5 py-0.5 text-[11px] font-medium text-ink-muted hover:border-border-strong hover:text-ink disabled:opacity-45 cursor-pointer"
          >
            {trimmingMem ? '释放中…' : '释放内存'}
          </button>
        </div>

        <div class="mt-3 flex items-center gap-5">
          <div>
            <div class="flex items-center gap-1.5 text-[11.5px] text-ink-muted">
              <span class="h-[7px] w-[7px] rounded-full" style="background:{ramStroke};"></span>
              <span>内存占用</span>
            </div>
            <div class="mt-0.5 tabular-nums text-[28px] font-semibold leading-none tracking-[-0.03em] text-ink">
              {liveRamPct !== null ? liveRamPct : '—'}<span class="ml-0.5 text-[13.5px] font-medium text-ink-subtle">{liveRamPct !== null ? '%' : ''}</span>
            </div>
            <div class="mt-1 font-mono text-[11px] text-ink-subtle">
              {liveRamUsed !== null && liveRamTotal !== null
                ? `${formatBytes(liveRamUsed)} / ${formatBytes(liveRamTotal)}`
                : '等待采样'}
            </div>
          </div>

          <div class="h-10 w-px bg-border"></div>

          <div>
            <div class="flex items-center gap-1.5 text-[11.5px] text-ink-muted">
              <span class="h-[7px] w-[7px] rounded-full" style="background:{cpuStroke};"></span>
              <span>CPU 负载</span>
            </div>
            <div class="mt-0.5 tabular-nums text-[28px] font-semibold leading-none tracking-[-0.03em] text-ink">
              {liveCpuPct !== null ? liveCpuPct : '—'}<span class="ml-0.5 text-[13.5px] font-medium text-ink-subtle">{liveCpuPct !== null ? '%' : ''}</span>
            </div>
            <div class="mt-1 truncate font-mono text-[11px] text-ink-subtle">
              {extra ? extra.telemetry.activePowerPlan : '手动刷新采样'}
            </div>
          </div>
        </div>
      </div>

      <div class="mt-3">
        <div class="relative h-[74px] w-full">
          <svg
            viewBox="0 0 600 74"
            preserveAspectRatio="none"
            class="block h-full w-full overflow-hidden rounded-[6px]"
            aria-hidden="true"
          >
            <defs>
              <linearGradient id="wd-ov-ram-g" x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stop-color={ramStroke} stop-opacity="0.24" />
                <stop offset="100%" stop-color={ramStroke} stop-opacity="0.01" />
              </linearGradient>
              <linearGradient id="wd-ov-cpu-g" x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stop-color={cpuStroke} stop-opacity="0.20" />
                <stop offset="100%" stop-color={cpuStroke} stop-opacity="0.01" />
              </linearGradient>
            </defs>
            <line x1="0" y1="21" x2="600" y2="21" stroke={chartGrid} vector-effect="non-scaling-stroke" stroke-dasharray="3 4" />
            <line x1="0" y1="48" x2="600" y2="48" stroke={chartGrid} vector-effect="non-scaling-stroke" stroke-dasharray="3 4" />
            {#if ramChart}
              <path d={ramChart.area} fill="url(#wd-ov-ram-g)" />
              <path d={ramChart.line} fill="none" stroke={ramStroke} stroke-width="2" vector-effect="non-scaling-stroke" stroke-linecap="round" />
            {/if}
            {#if cpuChart}
              <path d={cpuChart.area} fill="url(#wd-ov-cpu-g)" />
              <path d={cpuChart.line} fill="none" stroke={cpuStroke} stroke-width="1.8" vector-effect="non-scaling-stroke" stroke-linecap="round" />
            {/if}
          </svg>
          {#if ramChart}
            <span
              class="pointer-events-none absolute -right-[3px] h-[7px] w-[7px] -translate-y-1/2 rounded-full"
              style="top:{ramChart.yPct}%;background:{ramStroke};box-shadow:0 0 0 3px color-mix(in srgb, {ramStroke} 24%, transparent);"
            ></span>
          {/if}
          {#if cpuChart}
            <span
              class="pointer-events-none absolute -right-[3px] h-[6px] w-[6px] -translate-y-1/2 rounded-full"
              style="top:{cpuChart.yPct}%;background:{cpuStroke};box-shadow:0 0 0 3px color-mix(in srgb, {cpuStroke} 24%, transparent);"
            ></span>
          {/if}
        </div>
        <div class="mt-1.5 flex items-center justify-between font-mono text-[10.5px] text-ink-subtle/80">
          <span>{memEnabled ? '实时序列' : '快照基线'}</span>
          <span>{ramSeries.length > 0 ? `${ramSeries.length} 次采样` : '—'}</span>
          <span>当前</span>
        </div>
      </div>
    </div>

    <!-- Middle 3 cols: Dual-Channel Network -->
    <div class="wd-glass-card rounded-2xl p-4 lg:col-span-3 flex flex-col justify-between">
      <div class="flex items-center justify-between gap-2">
        <span class="text-[13px] font-semibold text-ink">双通道网络</span>
        {#if splitState}
          <span class="shrink-0 rounded-full bg-ok/14 px-2 py-0.5 text-[11px] font-medium text-ok">
            {splitState}
          </span>
        {:else}
          <span class="shrink-0 rounded-full bg-panel-alt px-2 py-0.5 text-[11px] text-ink-subtle">
            {ipEnabled ? '待探测' : '未开启'}
          </span>
        {/if}
      </div>

      <div class="my-3 space-y-2">
        <div class="wd-sub-tile rounded-[10px] px-2.5 py-2">
          <div class="flex items-center justify-between text-[11px] text-ink-muted">
            <span>国内直连 · CN</span>
            {#if ipSnap?.cnOnline}
              <span class="h-1.5 w-1.5 rounded-full bg-ok"></span>
            {/if}
          </div>
          <div class="mt-0.5 truncate font-mono text-[13px] font-semibold text-ink">
            {maskIpText(ipSnap?.cnIp)}
          </div>
        </div>
        <div class="wd-sub-tile rounded-[10px] px-2.5 py-2">
          <div class="flex items-center justify-between text-[11px] text-ink-muted">
            <span>海外 / 代理 · {ipSnap?.publicCountry || 'GLOBAL'}</span>
            {#if ipSnap?.publicOnline}
              <span class="h-1.5 w-1.5 rounded-full bg-accent"></span>
            {/if}
          </div>
          <div class="mt-0.5 truncate font-mono text-[13px] font-semibold text-ink">
            {maskIpText(ipSnap?.publicIp)}
          </div>
        </div>
      </div>

      <div class="flex items-center justify-between gap-2 text-[11.5px] text-ink-muted">
        <span class="truncate">
          {#if extra}
            {extra.telemetry.activeNetLabel}{extra.telemetry.activeNetSpeed ? ` · ${extra.telemetry.activeNetSpeed}` : ''}{ipSnap?.tunIp ? ' · TUN' : ''}
          {:else}
            —
          {/if}
        </span>
        <button
          type="button"
          onclick={() => appStore.navigate('network', 'ip', 'IP 变更监控')}
          class="shrink-0 font-medium text-accent hover:underline cursor-pointer"
        >
          详情 →
        </button>
      </div>
    </div>

    <!-- Right 3 cols: System Disk Storage -->
    <div class="wd-glass-card rounded-2xl p-4 lg:col-span-3 flex flex-col justify-between">
      <div class="flex items-center justify-between gap-2">
        <span class="text-[13px] font-semibold text-ink">
          {activeDisk ? `磁盘 ${normalizeDriveLabel(activeDisk.drive)}` : '系统盘'}
        </span>
        {#if extra && extra.telemetry.disks.length > 1}
          <div class="flex items-center gap-1">
            {#each extra.telemetry.disks.slice(0, 4) as d, i (d.drive)}
              <button
                type="button"
                onclick={() => (diskIdx = i)}
                class="rounded px-1.5 py-0.5 font-mono text-[10.5px] cursor-pointer {diskIdx === i
                  ? 'bg-accent-soft font-semibold text-accent'
                  : 'text-ink-subtle hover:text-ink'}"
              >
                {d.drive}
              </button>
            {/each}
          </div>
        {:else if ballStatus?.telemetry.ssdTempC != null}
          <span class="font-mono text-[11.5px] text-ink-muted">
            {ballStatus.telemetry.ssdTempC}°C
          </span>
        {/if}
      </div>

      <div class="my-2.5">
        {#if activeDisk}
          {@const usedPct = Math.max(0, Math.min(100, activeDisk.usedPercent))}
          {@const freePct = Math.max(0, 100 - usedPct)}
          <div class="flex items-baseline gap-1.5">
            <span class="tabular-nums text-[26px] font-semibold leading-none tracking-[-0.03em] text-ink">
              {formatBytes(activeDisk.freeBytes)}
            </span>
            <span class="text-[12px] text-ink-subtle">可用</span>
          </div>
          <div class="mt-1.5 font-mono text-[11px] text-ink-subtle">
            共 {formatBytes(activeDisk.totalBytes)} · 已用 {usedPct}%
          </div>
          <div
            class="mt-3.5 flex h-2.5 w-full gap-[1.5px] overflow-hidden rounded-full"
            style="background: var(--bg-track);"
          >
            <div
              class="h-full transition-all duration-300"
              style="width:{usedPct}%;background:{usedPct > 88 ? 'var(--status-danger)' : usedPct > 75 ? 'var(--status-warn)' : 'var(--accent-main)'};"
              title={`已用 ${usedPct}%`}
            ></div>
            <div
              class="h-full opacity-20"
              style="width:{freePct}%;background:transparent;"
              title={`剩余 ${freePct}%`}
            ></div>
          </div>
          <div class="mt-2.5 flex items-center justify-between text-[10.5px] text-ink-muted">
            <span class="inline-flex items-center gap-1">
              <span
                class="h-1.5 w-1.5 rounded-full"
                style="background:{usedPct > 88 ? 'var(--status-danger)' : usedPct > 75 ? 'var(--status-warn)' : 'var(--accent-main)'};"
              ></span>
              已用 {formatBytes(Math.max(0, activeDisk.totalBytes - activeDisk.freeBytes))}
            </span>
            <span class="inline-flex items-center gap-1">
              <span class="h-1.5 w-1.5 rounded-full" style="background:var(--bg-track);"></span>
              剩余 {freePct}%
            </span>
          </div>
        {:else}
          <div class="py-6 text-[12.5px] text-ink-subtle">读取磁盘中…</div>
        {/if}
      </div>

      <div class="flex items-center justify-between gap-2 text-[11.5px] text-ink-muted">
        <span class="truncate">SMART · 空间分析</span>
        <button
          type="button"
          disabled={!!activeDisk && activeDisk.drive !== taskStore.storageDrive && (taskStore.spaceLoading || taskStore.cacheCleaning)}
              onclick={() => {
                if (!activeDisk || taskStore.selectStorageDrive(activeDisk.drive)) {
                  appStore.navigate('hardware', 'caches', '磁盘空间与缓存清理');
                }
              }}
          class="shrink-0 font-medium text-accent hover:underline cursor-pointer"
        >
          清理 →
        </button>
      </div>
    </div>
  </div>
  {/snippet}

  {#snippet secGuards()}
  <!-- Row 2: 4 Tactile Control Center Live Guard Tiles -->
  <div class="guards wd-glass-card grid rounded-2xl p-1">
    <!-- IP Guard Tile -->
    <div class="flex min-w-0 items-center justify-between gap-2 rounded-xl px-3.5 py-3">
      <button
        type="button"
        onclick={() => appStore.navigate('network', 'ip', 'IP 变更监控')}
        class="flex min-w-0 flex-1 items-center gap-2.5 text-left cursor-pointer"
      >
        <span
          class="guard-icon flex h-9 w-9 shrink-0 items-center justify-center rounded-[11px] transition-colors {ipEnabled ? 'text-white' : 'text-ink-subtle'}"
          style="background:{ipEnabled ? 'linear-gradient(180deg, #4cd964 0%, #249b41 100%)' : 'var(--bg-track)'};"
        >
          <Globe size={16} />
        </span>
        <div class="min-w-0">
          <div class="truncate text-[13px] font-semibold text-ink">IP 变更监控</div>
          <div class="truncate text-[11.5px] text-ink-muted">
            {ipEnabled ? '双通道隔离 · 零跨区回退' : '已暂停'}
          </div>
        </div>
      </button>
      <button
        type="button"
        role="switch"
        aria-checked={ipEnabled}
        aria-label="开关 IP 变更监控"
        disabled={!appStore.inTauri || guardBusy === 'ip'}
        onclick={() => void toggleIpGuard()}
        class="wd-switch relative inline-flex h-[22px] w-[38px] shrink-0 items-center rounded-full p-0.5 transition-colors disabled:opacity-45 cursor-pointer"
      >
        <span
          class="h-[18px] w-[18px] rounded-full bg-white shadow-sm transition-transform duration-200 {ipEnabled ? 'translate-x-4' : 'translate-x-0'}"
        ></span>
      </button>
    </div>

    <!-- Memory Guard Tile -->
    <div class="flex min-w-0 items-center justify-between gap-2 rounded-xl px-3.5 py-3">
      <button
        type="button"
        onclick={() => appStore.navigate('hardware', 'memory', '连续内存守护')}
        class="flex min-w-0 flex-1 items-center gap-2.5 text-left cursor-pointer"
      >
        <span
          class="guard-icon flex h-9 w-9 shrink-0 items-center justify-center rounded-[11px] transition-colors {memEnabled ? 'text-white' : 'text-ink-subtle'}"
          style="background:{memEnabled ? 'linear-gradient(180deg, #3b9eff 0%, #0071e3 100%)' : 'var(--bg-track)'};"
        >
          <MemoryStick size={16} />
        </span>
        <div class="min-w-0">
          <div class="truncate text-[13px] font-semibold text-ink">连续内存守护</div>
          <div class="truncate text-[11.5px] text-ink-muted">
            {memEnabled
              ? `>${memThreshold}% 自动释放工作集`
              : '已暂停'}
          </div>
        </div>
      </button>
      <button
        type="button"
        role="switch"
        aria-checked={memEnabled}
        aria-label="开关连续内存守护"
        disabled={!appStore.inTauri || guardBusy === 'mem'}
        onclick={() => void toggleMemGuard()}
        class="wd-switch relative inline-flex h-[22px] w-[38px] shrink-0 items-center rounded-full p-0.5 transition-colors disabled:opacity-45 cursor-pointer"
      >
        <span
          class="h-[18px] w-[18px] rounded-full bg-white shadow-sm transition-transform duration-200 {memEnabled ? 'translate-x-4' : 'translate-x-0'}"
        ></span>
      </button>
    </div>

    <!-- Smart CPU Anti-Stutter Guard Tile -->
    <div class="flex min-w-0 items-center justify-between gap-2 rounded-xl px-3.5 py-3">
      <button
        type="button"
        onclick={() => appStore.navigate('hardware', 'cpu', 'CPU 防卡顿')}
        class="flex min-w-0 flex-1 items-center gap-2.5 text-left cursor-pointer"
      >
        <span
          class="guard-icon flex h-9 w-9 shrink-0 items-center justify-center rounded-[11px] transition-colors {cpuEnabled ? 'text-white' : 'text-ink-subtle'}"
          style="background:{cpuEngaged
            ? 'linear-gradient(180deg, #ff6b6b 0%, #dc2626 100%)'
            : cpuEnabled
              ? 'linear-gradient(180deg, #ffb340 0%, #e07a00 100%)'
              : 'var(--bg-track)'};"
        >
          <Zap size={16} />
        </span>
        <div class="min-w-0">
          <div class="truncate text-[13px] font-semibold text-ink">CPU 防卡顿</div>
          <div class="truncate text-[11.5px] text-ink-muted">
            {cpuEngaged
              ? `介入中 · 限流 ${appStore.cpuTick?.activeThrottledPids ?? 0} 个`
              : cpuEnabled
                ? `≥${cpuTrigger}% 自动留 ${cpuReserve} 核`
                : '已暂停'}
          </div>
        </div>
      </button>
      <button
        type="button"
        role="switch"
        aria-checked={cpuEnabled}
        aria-label="开关 CPU 防卡顿守护"
        disabled={!appStore.inTauri || guardBusy === 'cpu'}
        onclick={() => void toggleCpuGuard()}
        class="wd-switch relative inline-flex h-[22px] w-[38px] shrink-0 items-center rounded-full p-0.5 transition-colors disabled:opacity-45 cursor-pointer"
      >
        <span
          class="h-[18px] w-[18px] rounded-full bg-white shadow-sm transition-transform duration-200 {cpuEnabled ? 'translate-x-4' : 'translate-x-0'}"
        ></span>
      </button>
    </div>

    <!-- Floating Ball Tile -->
    <div class="flex min-w-0 items-center justify-between gap-2 rounded-xl px-3.5 py-3">
      <button
        type="button"
        onclick={() => appStore.navigate('settings')}
        class="flex min-w-0 flex-1 items-center gap-2.5 text-left cursor-pointer"
      >
        <span
          class="guard-icon flex h-9 w-9 shrink-0 items-center justify-center rounded-[11px] transition-colors {ballEnabled ? 'text-white' : 'text-ink-subtle'}"
          style="background:{ballEnabled ? 'linear-gradient(180deg, #a78bfa 0%, #6d5dfc 100%)' : 'var(--bg-track)'};"
        >
          <Orbit size={16} />
        </span>
        <div class="min-w-0">
          <div class="truncate text-[13px] font-semibold text-ink">桌面悬浮球</div>
          <div class="truncate text-[11.5px] text-ink-muted">
            {ballEnabled
              ? `${ballStatus?.config.autoScale ? '自动适配' : '手动缩放'} ${ballEffScale}`
              : '已关闭'}
          </div>
        </div>
      </button>
      <button
        type="button"
        role="switch"
        aria-checked={ballEnabled}
        aria-label="开关桌面悬浮球"
        disabled={!appStore.inTauri || guardBusy === 'ball'}
        onclick={() => void toggleFloatBall()}
        class="wd-switch relative inline-flex h-[22px] w-[38px] shrink-0 items-center rounded-full p-0.5 transition-colors disabled:opacity-45 cursor-pointer"
      >
        <span
          class="h-[18px] w-[18px] rounded-full bg-white shadow-sm transition-transform duration-200 {ballEnabled ? 'translate-x-4' : 'translate-x-0'}"
        ></span>
      </button>
    </div>
  </div>
  {/snippet}

  {#snippet secScenes()}
  <!-- Row 3: Direct-Click Focus-Style Scenario Tiles (zero nested card-in-card or repeated buttons!) -->
  <div>
    <div class="mb-2 flex items-center justify-between gap-2 px-0.5">
      <div class="flex flex-wrap items-baseline gap-2">
        <h3 class="text-[16px] font-semibold text-ink">工作场景</h3>
        <span class="text-[11.5px] text-ink-subtle">切换后可在操作记录中撤销</span>
      </div>
      <button
        type="button"
        onclick={() => (createOpen = true)}
        disabled={!appStore.inTauri}
        class="inline-flex items-center gap-1 text-[12px] font-medium text-accent hover:underline disabled:opacity-45 cursor-pointer"
      >
        <Plus size={13} />
        <span>新建场景</span>
      </button>
    </div>

    {#if extra}
      <div class="scenes grid gap-3">
        {#each extra.profiles as p (p.id)}
          {@const active = extra.lastAppliedProfileId === p.id}
          {@const pal = sceneColor(p.icon)}
          <div
            class="group relative flex flex-col justify-between rounded-[15px] p-3 text-left transition-all duration-150 hover:-translate-y-[1.5px] {active
              ? 'border border-accent/60 bg-accent-soft shadow-[inset_0_1px_0_rgba(255,255,255,0.24),0_10px_24px_-12px_var(--accent-glow)]'
              : 'wd-glass-card hover:border-border-strong'}"
          >
            <button
              type="button"
              onclick={() => void applyScene(p)}
              disabled={!!appStore.busyLabel}
              title={p.description}
              class="flex w-full flex-1 flex-col gap-2.5 text-left disabled:opacity-50 cursor-pointer"
            >
              <div class="flex w-full items-center justify-between">
                <span
                  class="flex h-8 w-8 items-center justify-center rounded-[10px] transition-colors {active ? 'text-white shadow-sm' : ''}"
                  style={active
                    ? `background:${pal.solid};color:#ffffff;`
                    : `background:${pal.soft};color:color-mix(in srgb, ${pal.solid} 72%, var(--text-ink));`}
                >
                  {#if p.icon === 'briefcase'}
                    <Briefcase size={15} />
                  {:else if p.icon === 'gamepad'}
                    <Gamepad2 size={15} />
                  {:else if p.icon === 'monitor'}
                    <Monitor size={15} />
                  {:else if p.icon === 'moon'}
                    <Moon size={15} />
                  {:else if p.icon === 'leaf'}
                    <Leaf size={15} />
                  {:else}
                    <Layers size={15} />
                  {/if}
                </span>

                {#if active}
                  <span class="inline-flex h-5 w-5 items-center justify-center rounded-full bg-accent-soft text-accent">
                    <Check size={12} strokeWidth={2.5} />
                  </span>
                {/if}
              </div>

              <div class="min-w-0">
                <div class="truncate text-[13px] font-semibold text-ink">{p.name}</div>
                <div class="mt-0.5 truncate text-[11.5px] text-ink-muted">
                  {compactSceneMeta(p)}
                </div>
                {#if !isSimple}
                  <div class="mt-1.5 flex flex-wrap gap-1 font-mono text-[10px] text-ink-subtle">
                    {#if p.powerPlan}
                      <span class="rounded bg-panel-alt px-1 py-0.5">{planHintLabel(p.powerPlan)}</span>
                    {/if}
                    {#if p.standbyIdleSecs !== null}
                      <span class="rounded bg-panel-alt px-1 py-0.5">眠 {Math.round(p.standbyIdleSecs / 60)}m</span>
                    {/if}
                  </div>
                {/if}
              </div>
            </button>

            {#if !p.builtin}
              <button
                type="button"
                onclick={() => (pendingDeleteScene = p)}
                title="删除自定义场景"
                class="absolute right-2 top-2 rounded-md p-1 text-ink-subtle opacity-0 transition-opacity hover:bg-danger/15 hover:text-danger group-hover:opacity-100 cursor-pointer"
              >
                <Trash2 size={12} />
              </button>
            {/if}
          </div>
        {/each}
      </div>
    {:else}
      <div class="wd-glass-card rounded-2xl py-6 text-center text-[12px] text-ink-subtle">
        {appStore.inTauri ? '正在加载场景方案…' : '桌面端连接后将显示 5 套预设及自定义场景'}
      </div>
    {/if}
  </div>
  {/snippet}

  {#snippet secKeepAwake()}
  <!-- Compact Keep-Awake (Caffeine) inline strip -->
  <div class="wd-glass-card flex flex-wrap items-center justify-between gap-3 rounded-2xl px-4 py-2.5">
    <div class="flex items-center gap-2 text-[12.5px]">
      <Coffee size={14.5} class="text-accent shrink-0" />
      <span class="font-medium text-ink">
        {isSimple ? '临时防休眠' : '临时防休眠（SetThreadExecutionState）'}
      </span>
      <span class="hidden text-[11.5px] text-ink-subtle sm:inline">退出软件自动恢复</span>
    </div>
    <div class="wd-seg inline-flex items-center rounded-[9px] p-0.5 text-[11.5px]">
      {#each awakeOptions as opt}
        {@const active = (ov?.keepAwakeMode ?? 'off') === opt.id}
        <button
          type="button"
          onclick={() => void appStore.setKeepAwake(opt.id)}
          disabled={!appStore.inTauri || !!appStore.busyLabel}
          title={opt.desc}
          class="rounded-[7px] px-2.5 py-1 font-medium disabled:opacity-45 cursor-pointer {active
            ? 'wd-seg-active text-ink'
            : 'text-ink-subtle hover:text-ink'}"
        >
          {isSimple ? opt.simpleLabel : opt.label}
        </button>
      {/each}
    </div>
  </div>
  {/snippet}

  {#snippet secRecent()}
  <!-- Quiet Recent Visits & External Portable Tools Bar -->
  {#if appStore.history.length > 0 || (appStore.externalTools.length > 0 && !hasAllExtToolsWidget)}
    <div class="flex flex-wrap items-center justify-between gap-3 px-0.5 text-[11.5px]">
      {#if appStore.history.length > 0}
        <div class="flex flex-wrap items-center gap-1.5">
          <span class="text-ink-subtle mr-0.5">最近</span>
          {#each appStore.history.slice(0, 6) as h (`${h.route}:${h.tab ?? ''}`)}
            <button
              type="button"
              onclick={() => appStore.navigate(h.route, h.tab, h.label)}
              class="rounded-full border border-border bg-panel-alt px-2.5 py-0.5 text-ink-muted hover:border-border-strong hover:text-ink cursor-pointer"
            >
              {h.label}
            </button>
          {/each}
        </div>
      {/if}

      {#if appStore.externalTools.length > 0 && !hasAllExtToolsWidget}
        <div class="flex flex-wrap items-center gap-1.5">
          {#each appStore.externalTools.slice(0, 4) as t (t.id)}
            <button
              type="button"
              onclick={() => void appStore.launchExternalTool(t.id)}
              disabled={!t.exists}
              class="inline-flex items-center gap-1 rounded-full border border-border bg-panel-alt px-2.5 py-0.5 font-mono text-ink hover:border-accent/50 hover:text-accent disabled:opacity-40 cursor-pointer"
            >
              <span>{t.name}</span>
              <ArrowUpRight size={11} />
            </button>
          {/each}
          <button
            type="button"
            onclick={() => openWidgetGallery('external')}
            class="text-accent hover:underline cursor-pointer"
          >
            固定为卡片
          </button>
          <span class="text-border-strong">·</span>
          <button
            type="button"
            onclick={() => appStore.navigate('toolbox', 'external', '我的便携工具')}
            class="text-ink-subtle hover:text-accent cursor-pointer"
          >
            管理 →
          </button>
        </div>
      {/if}
    </div>
  {/if}
  {/snippet}

  <!-- User-ordered Overview Sections -->
  {#each visibleSections as secId (secId)}
    {#if secId === 'shortcuts'}
      <nav class="shortcuts wd-glass-card rounded-2xl" aria-label="常用操作">
        {#each shortcuts as link (link.tab)}
          <button
            type="button"
            style:--tone={link.tone}
            onclick={() => appStore.navigate(link.route, link.tab, link.title)}
          >
            <span><link.icon size={18} strokeWidth={1.8} /></span>
            {link.title}
          </button>
        {/each}
      </nav>
    {:else if secId === 'telemetry'}
      {@render secTelemetry()}
    {:else if secId === 'guards'}
      {@render secGuards()}
    {:else if secId === 'widgets'}
      <DashboardWidgetsSection
        {extra}
        editing={widgetEditMode}
        onToggleEdit={() => (widgetEditMode = !widgetEditMode)}
        onOpenGallery={openWidgetGallery}
      />
    {:else if secId === 'scenes'}
      {@render secScenes()}
    {:else if secId === 'keep_awake'}
      {@render secKeepAwake()}
    {:else if secId === 'recent'}
      {@render secRecent()}
    {/if}
  {/each}

  {#if !hasAnyRenderedMainSection}
    <div class="wd-glass-card flex flex-wrap items-center justify-between gap-3 rounded-2xl border-dashed px-5 py-6">
      <div>
        <div class="text-[13.5px] font-semibold text-ink">当前首页区块已全部隐藏</div>
        <div class="mt-0.5 text-[12px] text-ink-subtle">可以添加自定义组件，或在「区块布局」中恢复内置区块。</div>
      </div>
      <div class="flex items-center gap-2">
        <button
          type="button"
          onclick={() => openWidgetGallery('external')}
          class="wd-btn-glass-pri rounded-full px-3.5 py-1.5 text-[12px] font-medium cursor-pointer"
        >
          添加组件
        </button>
        <button
          type="button"
          onclick={() => openWidgetGallery('layout')}
          class="rounded-full border border-border-strong bg-panel-alt px-3.5 py-1.5 text-[12px] text-ink hover:bg-panel cursor-pointer"
        >
          区块布局
        </button>
      </div>
    </div>
  {/if}

  <!-- Pinned Favorites (shown only when user has starred pages and not already shown in a favorites widget) -->
  {#if appStore.favorites.length > 0 && !hasFavoritesWidget}
    <div class="space-y-2 pt-1">
      <div class="flex items-center justify-between px-0.5">
        <span class="flex items-center gap-1.5 text-[12.5px] font-semibold text-ink-muted">
          <Star size={13} class="text-warn" fill="currentColor" />
          我的常用收藏
        </span>
        <span class="text-[11px] text-ink-subtle">悬停可调序或取消</span>
      </div>
      <div class="grid gap-2 sm:grid-cols-2 lg:grid-cols-4">
        {#each appStore.favorites as fav, idx (fav.id)}
          <div class="wd-glass-card group flex items-center justify-between gap-2 rounded-xl px-3 py-2 hover:border-border-strong">
            <button
              type="button"
              onclick={() => appStore.navigate(fav.route, fav.tab, fav.label)}
              class="flex min-w-0 flex-1 items-center gap-2 text-left cursor-pointer"
            >
              <ModuleIcon route={fav.route} size={14} class="shrink-0 text-accent" />
              <div class="min-w-0">
                <div class="truncate text-[12.5px] font-medium text-ink group-hover:text-accent">{fav.label}</div>
                <div class="truncate text-[10.5px] text-ink-subtle">{fav.desc}</div>
              </div>
            </button>
            <div class="flex shrink-0 items-center gap-0.5 opacity-0 transition-opacity group-hover:opacity-100">
              <button
                type="button"
                onclick={() => void appStore.moveFavorite(idx, -1)}
                disabled={idx === 0}
                class="rounded p-0.5 text-ink-subtle hover:text-ink disabled:opacity-25 cursor-pointer"
                title="左移"
              >
                <ArrowLeft size={11} />
              </button>
              <button
                type="button"
                onclick={() => void appStore.moveFavorite(idx, 1)}
                disabled={idx === appStore.favorites.length - 1}
                class="rounded p-0.5 text-ink-subtle hover:text-ink disabled:opacity-25 cursor-pointer"
                title="右移"
              >
                <ArrowRight size={11} />
              </button>
              <button
                type="button"
                onclick={() => void appStore.toggleFavorite(fav)}
                class="rounded p-0.5 text-ink-subtle hover:text-danger cursor-pointer"
                title="取消收藏"
              >
                <X size={11} />
              </button>
            </div>
          </div>
        {/each}
      </div>
    </div>
  {/if}

  <!-- Expert Mode Extras: Hardware Flags & Native Windows Quick Tools -->
  {#if !isSimple}
    {#if ov}
      <div class="flex flex-wrap items-center gap-2 pt-1 text-[11px]">
        <span class="rounded-full border border-border bg-panel-alt px-2.5 py-0.5 text-ink-muted inline-flex items-center gap-1.5">
          <Cpu size={11.5} class="text-ink-subtle" /> {ov.cpuName}
        </span>
        <span class="rounded-full border border-border bg-panel-alt px-2.5 py-0.5 text-ink-muted">
          {ov.power.hasBattery ? '笔记本' : '台式机'}
        </span>
        <span class="rounded-full border border-border bg-panel-alt px-2.5 py-0.5 {ov.power.supportsS3 ? 'text-ok' : 'text-ink-subtle'}">
          S3：{ov.power.supportsS3 ? '支持' : '无'}
        </span>
        <span class="rounded-full border border-border bg-panel-alt px-2.5 py-0.5 {ov.power.supportsHibernate ? 'text-ok' : 'text-ink-subtle'}">
          休眠：{ov.power.supportsHibernate ? (ov.power.hiberFilePresent ? '已启用' : '未启用') : '无'}
        </span>
        <span class="rounded-full border border-border bg-panel-alt px-2.5 py-0.5 text-ink-muted">
          快速启动：{ov.power.fastStartupEnabled === null ? '未知' : ov.power.fastStartupEnabled ? '开' : '关'}
        </span>
        <span class="rounded-full border border-border bg-panel-alt px-2.5 py-0.5 text-ink-muted">
          RDP：{ov.power.rdpEnabled === null ? '未知' : ov.power.rdpEnabled ? '开' : '关'}
        </span>
        <button
          type="button"
          onclick={() => appStore.navigate('audit')}
          class="rounded-full border border-border bg-panel-alt px-2.5 py-0.5 font-mono text-ink-muted hover:text-accent cursor-pointer inline-flex items-center gap-1"
        >
          <History size={11} /> 审计 {ov.auditCount} / 快照 {ov.snapshotCount}
        </button>
      </div>
    {/if}

    <div class="wd-glass-card rounded-2xl p-4 space-y-2.5">
      <div class="flex items-center justify-between text-[12.5px]">
        <span class="font-semibold text-ink">系统原生工具直达（白名单）</span>
        <span class="font-mono text-[11px] text-ink-subtle">
          DB {ov ? formatBytes(ov.dbSizeBytes) : '—'}
        </span>
      </div>
      <div class="grid grid-cols-2 gap-2 sm:grid-cols-4">
        {#each quickTools as tool}
          <button
            type="button"
            onclick={() => void appStore.openNativeTool(tool.id, tool.label)}
            disabled={!appStore.inTauri}
            class="wd-sub-tile flex items-center justify-between gap-2 rounded-xl px-3 py-2 text-left hover:border-border-strong hover:text-accent disabled:opacity-45 cursor-pointer"
          >
            <div class="min-w-0">
              <div class="truncate text-[12px] font-medium text-ink">{tool.label}</div>
              <div class="truncate font-mono text-[10px] text-ink-subtle">{tool.cmd}</div>
            </div>
            <ExternalLink size={11.5} class="shrink-0 text-ink-subtle" />
          </button>
        {/each}
      </div>
    </div>
  {/if}

  <!-- Collapsible 6-Hub Directory (keeps Overview serene above the fold) -->
  <div class="pt-0.5">
    <button
      type="button"
      onclick={() => (modulesExpanded = !modulesExpanded)}
      class="inline-flex items-center gap-1.5 text-[11.5px] text-ink-subtle hover:text-ink cursor-pointer"
    >
      {#if modulesExpanded}
        <ChevronDown size={13} />
        <span>收起功能分类索引</span>
      {:else}
        <ChevronRight size={13} />
        <span>展开全部 {PRIMARY_HUBS.length} 大功能分类索引</span>
      {/if}
    </button>

    {#if modulesExpanded}
      <div class="mt-2.5 grid grid-cols-1 gap-2.5 sm:grid-cols-2 lg:grid-cols-3">
        {#each PRIMARY_HUBS as hub (hub.id)}
          <button
            type="button"
            onclick={() => appStore.openHub(hub.id)}
            class="wd-glass-card group flex items-start gap-3 rounded-xl p-3.5 text-left hover:border-border-strong cursor-pointer"
          >
            <span
              class="wd-mac-badge flex h-8 w-8 shrink-0 items-center justify-center rounded-lg text-white"
              style="background: {hub.gradient};"
            >
              <FeatureIcon name={hub.icon} size={15} />
            </span>
            <div class="min-w-0 flex-1">
              <div class="flex items-center justify-between gap-2">
                <span class="truncate text-[13px] font-semibold text-ink group-hover:text-accent transition-colors">
                  {hub.label}
                </span>
                <span class="font-mono text-[10.5px] text-ink-subtle">
                  {getHubAllFeatures(hub).length} 项
                </span>
              </div>
              <p class="mt-0.5 line-clamp-2 text-[11.5px] leading-relaxed text-ink-muted">
                {hub.shortDesc}
              </p>
            </div>
          </button>
        {/each}
      </div>
    {/if}
  </div>
</div>

<!-- Custom Dashboard Widgets Gallery & Layout Modal -->
<DashboardWidgetModal
  open={widgetGalleryOpen}
  initialTab={widgetGalleryTab}
  openAddToolInitially={widgetGalleryAddTool}
  onClose={() => (widgetGalleryOpen = false)}
  onEnterEditMode={() => (widgetEditMode = true)}
/>

<!-- Create Custom Scene Profile Modal (100% preserved) -->
{#if createOpen}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    use:portal
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/48 p-4 backdrop-blur-sm"
    onclick={(e) => {
      if (e.target === e.currentTarget) createOpen = false;
    }}
    onkeydown={(e) => {
      if (e.key === 'Escape') createOpen = false;
    }}
  >
    <div
      class="dialog-in w-full max-w-md rounded-2xl border border-border-strong shadow-2xl overflow-hidden"
      style="background-color: var(--bg-solid);"
      role="dialog"
      aria-modal="true"
    >
      <div class="flex items-center justify-between border-b border-border px-5 py-3.5">
        <h3 class="text-[14.5px] font-semibold text-ink">新建我的快捷场景</h3>
        <button
          type="button"
          onclick={() => (createOpen = false)}
          class="rounded-md p-1 text-ink-subtle hover:bg-panel-alt hover:text-ink cursor-pointer"
        >
          <X size={15} />
        </button>
      </div>
      <div class="space-y-3.5 p-5 text-[12.5px]">
        <div>
          <label class="mb-1 block font-medium text-ink" for="sc-p-name">场景名称 *</label>
          <input
            id="sc-p-name"
            bind:value={newName}
            maxlength="40"
            placeholder="例如：深夜看电影 / 专注写代码"
            class="w-full rounded-lg border border-border bg-panel-alt px-3 py-1.5 text-ink outline-none focus:border-accent"
          />
        </div>
        <div>
          <label class="mb-1 block font-medium text-ink" for="sc-p-desc">一句话说明</label>
          <input
            id="sc-p-desc"
            bind:value={newDesc}
            maxlength="100"
            placeholder="例如：切换深色主题并保持屏幕常亮"
            class="w-full rounded-lg border border-border bg-panel-alt px-3 py-1.5 text-ink outline-none focus:border-accent"
          />
        </div>
        <div class="grid grid-cols-2 gap-3">
          <div>
            <label class="mb-1 block font-medium text-ink" for="sc-p-plan">性能与省电模式</label>
            <select
              id="sc-p-plan"
              bind:value={newPowerPlan}
              class="w-full rounded-lg border border-border bg-panel-alt px-2.5 py-1.5 text-ink outline-none"
            >
              <option value="">保持不变</option>
              <option value="balanced">平衡（推荐）</option>
              <option value="high">高性能</option>
              <option value="saver">节能静音</option>
            </select>
          </div>
          <div>
            <label class="mb-1 block font-medium text-ink" for="sc-p-awake">临时防休眠</label>
            <select
              id="sc-p-awake"
              bind:value={newKeepAwake}
              class="w-full rounded-lg border border-border bg-panel-alt px-2.5 py-1.5 text-ink outline-none"
            >
              <option value="">保持不变</option>
              <option value="off">关闭（按时睡眠）</option>
              <option value="system_only">不睡眠（可息屏）</option>
              <option value="system_and_display">屏幕一直亮着</option>
            </select>
          </div>
        </div>
        <div class="grid grid-cols-2 gap-3">
          <div>
            <label class="mb-1 block font-medium text-ink" for="sc-p-vid">自动息屏（分钟）</label>
            <input
              id="sc-p-vid"
              bind:value={newVideoMins}
              type="number"
              min="0"
              placeholder="留空=不改，0=从不"
              class="w-full rounded-lg border border-border bg-panel-alt px-3 py-1.5 font-mono text-ink outline-none focus:border-accent"
            />
          </div>
          <div>
            <label class="mb-1 block font-medium text-ink" for="sc-p-slp">自动睡眠（分钟）</label>
            <input
              id="sc-p-slp"
              bind:value={newSleepMins}
              type="number"
              min="0"
              placeholder="留空=不改，0=从不"
              class="w-full rounded-lg border border-border bg-panel-alt px-3 py-1.5 font-mono text-ink outline-none focus:border-accent"
            />
          </div>
        </div>
        <div>
          <label class="mb-1 block font-medium text-ink" for="sc-p-thm">Windows 系统主题</label>
          <select
            id="sc-p-thm"
            bind:value={newWinTheme}
            class="w-full rounded-lg border border-border bg-panel-alt px-2.5 py-1.5 text-ink outline-none"
          >
            <option value="">保持不变</option>
            <option value="light">切换为浅色主题</option>
            <option value="dark">切换为深色主题</option>
          </select>
        </div>
      </div>
      <div class="flex justify-end gap-2 border-t border-border bg-panel-alt px-5 py-3">
        <button
          type="button"
          onclick={() => (createOpen = false)}
          class="rounded-full border border-border px-3.5 py-1.5 text-[12px] text-ink-muted hover:text-ink cursor-pointer"
        >
          取消
        </button>
        <button
          type="button"
          onclick={() => void saveCustomScene()}
          disabled={!!appStore.busyLabel}
          class="wd-btn-glass-pri rounded-full px-4 py-1.5 text-[12px] font-medium hover:opacity-92 cursor-pointer"
        >
          保存场景
        </button>
      </div>
    </div>
  </div>
{/if}

{#if pendingDeleteScene}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    use:portal
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/48 p-4 backdrop-blur-sm"
    onclick={(e) => {
      if (e.target === e.currentTarget) pendingDeleteScene = null;
    }}
    onkeydown={(e) => {
      if (e.key === 'Escape') pendingDeleteScene = null;
    }}
  >
    <div
      class="dialog-in w-full max-w-sm rounded-2xl border border-border-strong shadow-2xl overflow-hidden"
      style="background-color: var(--bg-solid);"
      role="dialog"
      aria-modal="true"
    >
      <div class="flex items-center justify-between border-b border-border px-5 py-3.5">
        <h3 class="text-[14.5px] font-semibold text-ink">确认删除自定义场景？</h3>
        <button
          type="button"
          onclick={() => (pendingDeleteScene = null)}
          class="rounded-md p-1 text-ink-subtle hover:bg-panel-alt hover:text-ink cursor-pointer"
        >
          <X size={15} />
        </button>
      </div>
      <div class="space-y-2 p-5 text-[12.5px] leading-relaxed text-ink-muted">
        <p>
          确定要删除自定义场景 <strong class="text-ink">「{pendingDeleteScene.name}」</strong> 吗？
        </p>
        <p class="text-[12px] text-ink-subtle">删除后如需找回，可在审计日志中一键撤销恢复。</p>
      </div>
      <div class="flex justify-end gap-2 border-t border-border bg-panel-alt px-5 py-3">
        <button
          type="button"
          onclick={() => (pendingDeleteScene = null)}
          class="rounded-full border border-border px-3.5 py-1.5 text-[12px] text-ink-muted hover:text-ink cursor-pointer"
        >
          取消
        </button>
        <button
          type="button"
          onclick={() => void confirmDeleteCustomScene()}
          disabled={!!appStore.busyLabel}
          class="rounded-full bg-danger px-4 py-1.5 text-[12px] font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
        >
          确认删除
        </button>
      </div>
    </div>
  </div>
{/if}

<style>
  .dash-actions button {
    height: 34px;
    padding-inline: var(--space-lg);
    border-radius: 12px;
    font-size: 13px;
  }
  .dash-actions .refresh-icon { width: 34px; padding: 0; }
  .shortcuts {
    display: grid;
    grid-template-columns: repeat(5, minmax(0, 1fr));
    padding: var(--space-xs);
  }
  .shortcuts button {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--space-md);
    font-size: 14px;
    font-weight: 500;
    padding: var(--space-md) var(--space-xs);
    border-radius: 13px;
    cursor: pointer;
    position: relative;
  }
  .shortcuts button:hover { background: var(--sidebar-hover-bg); }
  .shortcuts button + button::before {
    content: '';
    position: absolute;
    left: 0;
    height: 26px;
    border-left: 1px solid var(--line-border);
  }
  .shortcuts span {
    display: grid;
    place-items: center;
    width: 34px;
    height: 34px;
    flex-shrink: 0;
    background: color-mix(in srgb, var(--tone) 14%, transparent);
    color: color-mix(in srgb, var(--tone) 66%, var(--text-ink));
    border-radius: 11px;
  }
  .telemetry { grid-template-columns: minmax(0, 1.85fr) repeat(2, minmax(0, 1fr)); }
  .telemetry > div { min-width: 0; padding: var(--panel-inset); grid-column: auto; }
  .telemetry > div:first-child {
    background-image: radial-gradient(ellipse 80% 135% at 0% 0%, var(--accent-soft), transparent), var(--glass-card-sheen);
  }
  .telemetry .wd-sub-tile { border: 0; padding: var(--space-sm) var(--space-md); border-radius: 12px; }
  .guards { grid-template-columns: repeat(4, minmax(0, 1fr)); }
  .guards > div:hover { background: var(--sidebar-hover-bg); }
  .scenes { grid-template-columns: repeat(5, minmax(0, 1fr)); }
  .scenes > div, .scenes button > div { min-width: 0; max-width: 100%; }
  .scenes > div { padding: var(--space-lg); }
  @container (max-width: 1000px) {
    .guards { grid-template-columns: repeat(2, minmax(0, 1fr)); }
    .scenes { grid-template-columns: repeat(3, minmax(0, 1fr)); }
  }
  @container (max-width: 855px) {
    .telemetry { grid-template-columns: repeat(2, minmax(0, 1fr)); }
    .telemetry > div:first-child { grid-column: 1 / -1; }
    .shortcuts button { font-size: 13px; gap: var(--space-sm); padding-block: var(--space-sm); }
  }
  @container (max-width: 720px) {
    .shortcuts button { flex-direction: column; font-size: 12px; gap: var(--space-xs); }
  }
  @container (max-width: 560px) {
    .scenes, .guards, .telemetry { grid-template-columns: minmax(0, 1fr); }
    .shortcuts { grid-template-columns: repeat(auto-fit, minmax(96px, 1fr)); }
  }
</style>
