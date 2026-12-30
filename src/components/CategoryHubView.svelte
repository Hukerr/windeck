<script lang="ts">
  import {
    Activity,
    ArrowDown,
    ArrowUp,
    Battery,
    ChevronDown,
    ChevronRight,
    Cpu,
    Globe,
    HardDrive,
    MemoryStick,
  } from 'lucide-svelte';
  import { api, formatApiError } from '../lib/api';
  import { formatBytes } from '../lib/format';
  import {
    getHubById,
    type HubFeatureItem,
    type InlineToggleKind,
    type PrimaryHubId,
  } from '../lib/navigation';
  import { prefetchView } from '../lib/routes';
  import { appStore } from '../lib/stores/app.svelte';
  import type { DashboardExtra, FloatBallStatus, ProxyTrafficStatus } from '../lib/types';
  import FeatureIcon from './FeatureIcon.svelte';

  interface Props {
    hubId: PrimaryHubId;
  }

  let { hubId }: Props = $props();

  let hub = $derived(getHubById(hubId));
  let isSimple = $derived(appStore.settings.uiMode === 'simple');

  let expandedSections = $state<Record<string, boolean>>({});
  let toggleBusy = $state<InlineToggleKind | null>(null);
  let ballStatus = $state<FloatBallStatus | null>(null);
  let perfExtra = $state<DashboardExtra | null>(null);
  let proxyStatus = $state<ProxyTrafficStatus | null>(null);

  // Lazy-fetch lightweight status only for the hub currently viewed
  $effect(() => {
    const id = hubId;
    if (!appStore.inTauri) return;
    if (id === 'desktop') {
      void api
        .getFloatBallStatus()
        .then((st) => (ballStatus = st))
        .catch(() => {});
    }
    if (id === 'net') {
      void api
        .getProxyTrafficStatus()
        .then((st) => {
          proxyStatus = st;
          appStore.proxyTrafficCfg = st.config;
        })
        .catch(() => {});
    }
    if (id === 'perf') {
      void api
        .getDashboardExtra()
        .then((d) => (perfExtra = d))
        .catch(() => {});
    }
  });

  let effectiveProxyRunning = $derived(
    Boolean(appStore.proxyTrafficTick?.running ?? proxyStatus?.running ?? appStore.proxyTrafficCfg?.enabled),
  );
  let effectiveProxyTodayBytes = $derived(
    appStore.proxyTrafficTick
      ? appStore.proxyTrafficTick.today.proxyRx + appStore.proxyTrafficTick.today.proxyTx
      : proxyStatus
        ? proxyStatus.today.proxyRx + proxyStatus.today.proxyTx
        : null,
  );
  let effectiveProxyRxBps = $derived(
    appStore.proxyTrafficTick?.liveProxyRxBps ?? proxyStatus?.liveProxyRxBps ?? 0,
  );
  let effectiveProxyTxBps = $derived(
    appStore.proxyTrafficTick?.liveProxyTxBps ?? proxyStatus?.liveProxyTxBps ?? 0,
  );

  function formatRate(bps: number): string {
    if (!Number.isFinite(bps) || bps <= 0) return '0 B/s';
    return `${formatBytes(bps)}/s`;
  }

  function isToggleOn(kind: InlineToggleKind): boolean {
    switch (kind) {
      case 'proxy_traffic':
        return effectiveProxyRunning;
      case 'ip_guard':
        return Boolean(appStore.ipTick?.running);
      case 'cpu_guard':
        return Boolean(appStore.cpuTick?.running ?? appStore.cpuCfg?.enabled);
      case 'mem_guard':
        return Boolean(appStore.memTick?.monitorEnabled);
      case 'cursor_guard':
        return Boolean(appStore.cursorTick?.running);
      case 'float_ball':
        return Boolean(ballStatus?.config.enabled);
    }
  }

  function liveStatusPill(item: HubFeatureItem): { text: string; tone: 'ok' | 'accent' | 'warn' | 'muted' } | null {
    if (item.inlineToggle === 'proxy_traffic') {
      if (effectiveProxyRunning) {
        return {
          text:
            effectiveProxyTodayBytes !== null
              ? `统计中 · 今日 ${formatBytes(effectiveProxyTodayBytes)}`
              : '统计中',
          tone: 'ok',
        };
      }
      return { text: '未开启', tone: 'muted' };
    }
    if (item.inlineToggle === 'ip_guard') {
      const tick = appStore.ipTick;
      if (tick?.running) {
        const unread = tick.snapshot.unreadChanges ?? 0;
        return unread > 0
          ? { text: `${unread} 条新变更`, tone: 'warn' }
          : { text: '监控中', tone: 'ok' };
      }
      return { text: '未开启', tone: 'muted' };
    }
    if (item.inlineToggle === 'cpu_guard') {
      const tick = appStore.cpuTick;
      if (tick?.running) {
        return tick.engaged
          ? { text: `护航中 · ${tick.activeThrottledPids} 进程`, tone: 'warn' }
          : { text: '守护中', tone: 'ok' };
      }
      return { text: '未开启', tone: 'muted' };
    }
    if (item.inlineToggle === 'mem_guard') {
      const tick = appStore.memTick;
      if (tick?.monitorEnabled) {
        return { text: `当前 ${tick.current.loadPercent}%`, tone: tick.current.loadPercent >= 85 ? 'warn' : 'ok' };
      }
      return null;
    }
    if (item.inlineToggle === 'cursor_guard') {
      const tick = appStore.cursorTick;
      if (tick?.running) {
        return { text: '蹲守中', tone: 'ok' };
      }
      return { text: '未开启', tone: 'muted' };
    }
    if (item.inlineToggle === 'float_ball') {
      if (ballStatus) {
        return ballStatus.config.enabled ? { text: '显示中', tone: 'ok' } : { text: '已隐藏', tone: 'muted' };
      }
      return null;
    }
    if (item.id === 'feat:bt-battery') {
      const devs = appStore.btTick?.devices ?? [];
      if (devs.length > 0) {
        const low = devs.filter((d) => d.batteryPercent !== null && d.batteryPercent <= 20).length;
        return low > 0
          ? { text: `${devs.length} 台 · ${low} 台低电`, tone: 'warn' }
          : { text: `${devs.length} 台已识别`, tone: 'accent' };
      }
    }
    if (item.id === 'feat:ext-tools' && appStore.externalTools.length > 0) {
      return { text: `${appStore.externalTools.length} 个工具`, tone: 'accent' };
    }
    return null;
  }

  async function handleInlineToggle(kind: InlineToggleKind, e: MouseEvent) {
    e.stopPropagation();
    if (!appStore.inTauri || toggleBusy) return;
    toggleBusy = kind;
    try {
      if (kind === 'proxy_traffic') {
        const st = await api.getProxyTrafficStatus();
        const nextEnabled = !st.config.enabled;
        const res = await api.saveProxyTrafficConfig({ ...st.config, enabled: nextEnabled });
        proxyStatus = res;
        appStore.proxyTrafficCfg = res.config;
        if (appStore.proxyTrafficTick) {
          appStore.proxyTrafficTick = { ...appStore.proxyTrafficTick, running: res.running };
        }
        appStore.pushToast(
          'info',
          res.config.enabled ? '梯子分软件流量统计已开启' : '梯子流量统计已暂停',
        );
      } else if (kind === 'ip_guard') {
        const st = await api.getIpGuardStatus();
        const res = await api.saveIpGuardConfig({ ...st.config, enabled: !st.config.enabled });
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
      } else if (kind === 'cpu_guard') {
        const st = await api.getCpuGuardStatus();
        const res = await api.saveCpuGuardConfig({ ...st.config, enabled: !st.config.enabled });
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
      } else if (kind === 'mem_guard') {
        const st = await api.getMemoryGuardStatus();
        const res = await api.saveMemoryGuardConfig({
          ...st.config,
          monitorEnabled: !st.config.monitorEnabled,
        });
        appStore.pushToast(
          'info',
          res.config.monitorEnabled ? '已开启物理内存监控' : '已关闭物理内存监控',
        );
      } else if (kind === 'cursor_guard') {
        const st = await api.getCursorGuardStatus();
        const res = await api.saveCursorGuardConfig({ ...st.config, enabled: !st.config.enabled });
        appStore.pushToast(
          'info',
          res.config.enabled ? '鼠标锁定守护已开启' : '鼠标锁定守护已暂停',
        );
      } else if (kind === 'float_ball') {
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
      }
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      toggleBusy = null;
    }
  }

  function pillClass(tone: 'ok' | 'accent' | 'warn' | 'muted'): string {
    switch (tone) {
      case 'ok':
        return 'bg-ok/14 text-ok';
      case 'warn':
        return 'bg-warn/15 text-warn';
      case 'accent':
        return 'bg-accent-soft text-accent';
      default:
        return 'bg-surface text-ink-subtle';
    }
  }

  let primaryDisk = $derived(perfExtra?.telemetry.disks[0] ?? null);
  let btDevices = $derived((appStore.btTick?.devices ?? []).slice(0, 4));
</script>

<div class="mx-auto max-w-[1200px] space-y-6 pb-4">
  <!-- Clean macOS-Settings-Style Hub Header -->
  <header class="flex flex-wrap items-center justify-between gap-3">
    <div class="flex min-w-0 items-center gap-3.5">
      <span
        class="wd-mac-badge flex h-11 w-11 shrink-0 items-center justify-center rounded-[13px] text-white"
        style="background: {hub.gradient};"
        aria-hidden="true"
      >
        <FeatureIcon name={hub.icon} size={21} />
      </span>
      <div class="min-w-0">
        <h2 class="text-[26px] font-semibold tracking-tight text-ink leading-tight">
          {hub.label}
        </h2>
        <p class="mt-0.5 text-[12.5px] text-ink-subtle">
          {hub.shortDesc}
        </p>
      </div>
    </div>
  </header>

  <!-- Contextual Live Summary Strip (only for Hubs with real-time telemetry) -->
  {#if hubId === 'net'}
    {@const iTick = appStore.ipTick}
    <section class="grid gap-3 sm:grid-cols-2">
      <button
        type="button"
        onmouseenter={() => prefetchView('network')}
        onclick={() => appStore.navigate('network', 'traffic', '梯子分软件流量统计', 'net')}
        class="wd-glass-card group flex items-center justify-between gap-3 rounded-2xl px-4 py-3.5 text-left transition-colors hover:border-border-strong cursor-pointer"
      >
        <div class="min-w-0 space-y-1">
          <div class="flex items-center gap-2 text-[11.5px] font-medium text-ink-muted">
            <Activity size={13.5} class="text-accent shrink-0" />
            <span>今日走梯子流量</span>
            <span class="rounded-full px-1.5 py-0.5 text-[10px] {effectiveProxyRunning ? 'bg-ok/14 text-ok' : 'bg-surface text-ink-subtle'}">
              {effectiveProxyRunning ? '统计中' : '待开启'}
            </span>
          </div>
          <div class="flex items-baseline gap-2.5">
            <span class="font-mono text-[18px] font-semibold tabular-nums text-ink">
              {effectiveProxyTodayBytes !== null ? formatBytes(effectiveProxyTodayBytes) : '—'}
            </span>
            {#if effectiveProxyRunning}
              <span class="inline-flex items-center gap-1.5 font-mono text-[11px] text-ink-subtle tabular-nums">
                <span class="inline-flex items-center gap-0.5 text-ok"><ArrowDown size={10} />{formatRate(effectiveProxyRxBps)}</span>
                <span class="inline-flex items-center gap-0.5 text-accent"><ArrowUp size={10} />{formatRate(effectiveProxyTxBps)}</span>
              </span>
            {/if}
          </div>
        </div>
        <ChevronRight size={16} class="shrink-0 text-ink-subtle transition-transform group-hover:translate-x-0.5 group-hover:text-ink" />
      </button>

      <button
        type="button"
        onmouseenter={() => prefetchView('network')}
        onclick={() => appStore.navigate('network', 'ip', '双通道公网 IP 监控', 'net')}
        class="wd-glass-card group flex items-center justify-between gap-3 rounded-2xl px-4 py-3.5 text-left transition-colors hover:border-border-strong cursor-pointer"
      >
        <div class="min-w-0 space-y-1">
          <div class="flex items-center gap-2 text-[11.5px] font-medium text-ink-muted">
            <Globe size={13.5} class="text-ok shrink-0" />
            <span>双通道公网 IP</span>
            <span class="rounded-full px-1.5 py-0.5 text-[10px] {iTick?.running ? 'bg-ok/14 text-ok' : 'bg-surface text-ink-subtle'}">
              {iTick?.running ? '监控中' : '待开启'}
            </span>
          </div>
          <div class="flex flex-wrap items-center gap-x-3 gap-y-0.5 font-mono text-[12px] tabular-nums">
            <span class="text-ink">
              直连 {iTick?.snapshot.cnIp ?? '—'}
            </span>
            <span class="text-ink-muted">
              代理 {iTick?.snapshot.publicIp ?? '—'}
            </span>
          </div>
        </div>
        <ChevronRight size={16} class="shrink-0 text-ink-subtle transition-transform group-hover:translate-x-0.5 group-hover:text-ink" />
      </button>
    </section>
  {:else if hubId === 'perf' && appStore.overview}
    {@const ov = appStore.overview}
    {@const memPct = appStore.memTick?.current.loadPercent ?? ov.memoryLoadPercent}
    {@const cpuPct = appStore.cpuTick?.running ? Math.round(appStore.cpuTick.current.cpuPercent) : perfExtra ? Math.round(perfExtra.telemetry.cpuUsagePercent) : null}
    <section class="grid gap-3 sm:grid-cols-3">
      <button
        type="button"
        onmouseenter={() => prefetchView('hardware')}
        onclick={() => appStore.navigate('hardware', 'memory', '内存监控、泄漏诊断与释放', 'perf')}
        class="wd-glass-card group flex items-center justify-between rounded-2xl px-4 py-3 text-left transition-colors hover:border-border-strong cursor-pointer"
      >
        <div>
          <div class="flex items-center gap-1.5 text-[11.5px] text-ink-muted">
            <MemoryStick size={13} class="text-accent" />
            <span>当前内存</span>
          </div>
          <div class="mt-0.5 font-mono text-[18px] font-semibold tabular-nums {memPct >= 85 ? 'text-warn' : 'text-ink'}">
            {memPct}%
          </div>
        </div>
        <ChevronRight size={15} class="text-ink-subtle transition-transform group-hover:translate-x-0.5" />
      </button>

      <button
        type="button"
        onmouseenter={() => prefetchView('hardware')}
        onclick={() => appStore.navigate('hardware', 'cpu', 'CPU 防卡顿守护与真凶诊断', 'perf')}
        class="wd-glass-card group flex items-center justify-between rounded-2xl px-4 py-3 text-left transition-colors hover:border-border-strong cursor-pointer"
      >
        <div>
          <div class="flex items-center gap-1.5 text-[11.5px] text-ink-muted">
            <Cpu size={13} class="text-ok" />
            <span>CPU 负载</span>
          </div>
          <div class="mt-0.5 font-mono text-[18px] font-semibold tabular-nums text-ink">
            {cpuPct !== null ? `${cpuPct}%` : '—'}
          </div>
        </div>
        <ChevronRight size={15} class="text-ink-subtle transition-transform group-hover:translate-x-0.5" />
      </button>

      <button
        type="button"
        onmouseenter={() => prefetchView('hardware')}
        onclick={() => appStore.navigate('hardware', 'space', '空间占用与大文件分析', 'perf')}
        class="wd-glass-card group flex items-center justify-between rounded-2xl px-4 py-3 text-left transition-colors hover:border-border-strong cursor-pointer"
      >
        <div>
          <div class="flex items-center gap-1.5 text-[11.5px] text-ink-muted">
            <HardDrive size={13} class="text-warn" />
            <span>系统盘可用</span>
          </div>
          <div class="mt-0.5 font-mono text-[18px] font-semibold tabular-nums text-ink">
            {primaryDisk ? formatBytes(primaryDisk.freeBytes) : '—'}
          </div>
        </div>
        <ChevronRight size={15} class="text-ink-subtle transition-transform group-hover:translate-x-0.5" />
      </button>
    </section>
  {:else if hubId === 'devices' && btDevices.length > 0}
    <section class="wd-glass-card rounded-2xl px-4 py-3">
      <div class="mb-2 flex items-center justify-between">
        <span class="flex items-center gap-1.5 text-[12px] font-semibold text-ink-muted">
          <Battery size={13.5} class="text-ok" />
          已识别无线外设实时电量
        </span>
        <button
          type="button"
          onclick={() => appStore.navigate('display', 'bluetooth', '无线外设电量（蓝牙 / 2.4G）', 'devices')}
          class="text-[11.5px] text-accent hover:underline cursor-pointer"
        >
          查看全部 →
        </button>
      </div>
      <div class="grid gap-2 sm:grid-cols-2 lg:grid-cols-4">
        {#each btDevices as dev (dev.id)}
          <div class="wd-sub-tile flex items-center justify-between gap-2 rounded-xl px-3 py-2">
            <span class="truncate text-[12px] font-medium text-ink">{dev.name}</span>
            <span
              class="shrink-0 font-mono text-[12px] font-semibold tabular-nums {dev.batteryPercent !== null && dev.batteryPercent <= 20
                ? 'text-danger'
                : 'text-ok'}"
            >
              {dev.batteryPercent !== null ? `${dev.batteryPercent}%` : '在线'}
            </span>
          </div>
        {/each}
      </div>
    </section>
  {/if}

  <!-- Apple-Settings Grouped Feature Cards -->
  {#each hub.sections as section (section.id)}
    {@const collapsed = Boolean(section.collapsibleInSimple && isSimple && !expandedSections[section.id])}
    <section class="space-y-2">
      {#if collapsed}
        <button
          type="button"
          onclick={() => (expandedSections[section.id] = true)}
          class="flex w-full items-center justify-between rounded-2xl border border-dashed border-border bg-panel/45 px-4 py-2.5 text-[12.5px] text-ink-muted transition-colors hover:border-border-strong hover:text-ink cursor-pointer"
        >
          <span class="flex items-center gap-2">
            <ChevronRight size={14} class="text-ink-subtle" />
            <span>展开 {section.items.length} 项{section.title}</span>
            <span class="hidden text-[11.5px] text-ink-subtle sm:inline">
              （{section.items.map((i) => i.title.split(' ')[0]).join(' / ')}）
            </span>
          </span>
          <span class="text-[11px] text-ink-subtle">按需查看</span>
        </button>
      {:else}
        <div class="flex items-center justify-between px-1">
          <h3 class="text-[15px] font-semibold tracking-tight text-ink">
            {section.title}
          </h3>
          {#if section.collapsibleInSimple && isSimple}
            <button
              type="button"
              onclick={() => (expandedSections[section.id] = false)}
              class="inline-flex items-center gap-1 text-[11px] text-ink-subtle hover:text-ink cursor-pointer"
            >
              <ChevronDown size={12.5} />
              <span>收起</span>
            </button>
          {/if}
        </div>

        <div class="feature-list wd-glass-card overflow-hidden rounded-2xl">
          {#each section.items as item (item.id)}
            {@const live = liveStatusPill(item)}
            {@const hasToggle = Boolean(item.inlineToggle)}
            {@const toggleOn = item.inlineToggle ? isToggleOn(item.inlineToggle) : false}
            <div
              role="button"
              tabindex="0"
              onmouseenter={() => prefetchView(item.route)}
              onfocus={() => prefetchView(item.route)}
              onclick={() => appStore.navigate(item.route, item.tab, item.title, hub.id)}
              onkeydown={(e) => {
                if (e.currentTarget === e.target && (e.key === 'Enter' || e.key === ' ')) {
                  e.preventDefault();
                  appStore.navigate(item.route, item.tab, item.title, hub.id);
                }
              }}
              class="group flex min-w-0 items-center gap-4 px-5 py-4 transition-colors hover:bg-panel-alt/65 cursor-pointer outline-none focus-visible:bg-panel-alt/75"
            >
              {#if item.icon}
                <span
                  class="wd-mac-badge flex h-9 w-9 shrink-0 items-center justify-center rounded-[10px] text-white"
                  style="background: {item.iconBg};"
                  aria-hidden="true"
                >
                  <FeatureIcon name={item.icon} size={17} />
                </span>
              {/if}

              <div class="min-w-0 flex-1 space-y-0.5">
                <div class="flex flex-wrap items-center gap-1.5">
                  <span class="text-[13.5px] font-semibold text-ink group-hover:text-accent transition-colors">
                    {item.title}
                  </span>
                  {#if live}
                    <span class="rounded-full px-2 py-0.5 text-[10.5px] font-medium leading-tight {pillClass(live.tone)}">
                      {live.text}
                    </span>
                  {:else if item.badge}
                    <span class="rounded-full bg-accent-soft px-2 py-0.5 text-[10.5px] font-medium leading-tight text-accent">
                      {item.badge}
                    </span>
                  {/if}
                </div>
                {#if item.desc}
                  <p class="text-pretty text-[12px] text-ink-subtle" title={item.desc}>
                    {item.desc}
                  </p>
                {/if}
              </div>

              <div class="flex shrink-0 items-center gap-2.5">
                {#if hasToggle && item.inlineToggle}
                  {@const kind = item.inlineToggle}
                  {#if kind === 'mem_guard'}<span class="text-[11px] text-ink-subtle">物理内存监控</span>{/if}
                  <button
                    type="button"
                    role="switch"
                    aria-checked={toggleOn}
                    aria-label={kind === 'mem_guard' ? '物理内存监控' : `快捷开关${item.title}`}
                    title={kind === 'mem_guard' ? '物理内存监控' : toggleOn ? '点击暂停守护' : '点击立即开启'}
                    disabled={!appStore.inTauri || toggleBusy !== null}
                    onclick={(e) => void handleInlineToggle(kind, e)}
                    class="relative inline-flex h-[22px] w-[38px] shrink-0 items-center rounded-full p-[2px] transition-colors cursor-pointer disabled:opacity-45 {toggleOn
                      ? 'bg-ok'
                      : 'bg-border-strong/80 hover:bg-border-strong'}"
                  >
                    <span
                      class="h-[18px] w-[18px] rounded-full bg-white shadow-xs transition-transform {toggleOn
                        ? 'translate-x-[16px]'
                        : 'translate-x-0'}"
                    ></span>
                  </button>
                {/if}
                <ChevronRight
                  size={16}
                  class="text-ink-subtle/75 transition-transform group-hover:translate-x-0.5 group-hover:text-ink"
                />
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </section>
  {/each}
</div>

<style>
  .feature-list {
    display: grid;
    gap: 1px;
  }
  .feature-list > div {
    outline: 1px solid color-mix(in srgb, var(--line-border) 55%, transparent);
  }
  .feature-list > div:focus-visible { outline: 2px solid var(--accent-main); outline-offset: -3px; }
  @container (min-width: 1020px) {
    .feature-list:has(> div:nth-child(4)) {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
    .feature-list > div:last-child:nth-child(odd) { grid-column: 1 / -1; }
  }
</style>
