<script lang="ts">
  import { onDestroy } from 'svelte';
  import {
    Activity,
    Copy,
    Eye,
    EyeOff,
    Gauge,
    Globe,
    RefreshCw,
    RotateCcw,
    Wifi,
  } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { formatBytes } from '../../lib/format';
  import { appStore } from '../../lib/stores/app.svelte';
  import { taskStore } from '../../lib/stores/tasks.svelte';
  import SpeedTestPanel from './SpeedTestPanel.svelte';
  import type {
    ActiveNetConnection,
    NetAdapterInfo,
    PublicIpInfo,
    TrafficSample,
    WifiProfileSecret,
  } from '../../lib/types';

  const tools = [
    { id: 'speed', label: '宽带测速' },
    { id: 'diag-dns', label: 'DNS 延迟' },
    { id: 'diag-ip', label: '公网 IP' },
    { id: 'diag-repair', label: '断网修复' },
  ] as const;
  interface Props {
    diagnostic?: (typeof tools)[number]['id'];
    mode: 'wifi' | 'diag' | 'traffic';
    adapters?: NetAdapterInfo[];
    onApplyDns?: (alias: string, servers: string[]) => Promise<void>;
  }

  let { mode, diagnostic = $bindable('speed'), adapters = [], onApplyDns }: Props = $props();
  let isSimple = $derived(appStore.settings.uiMode === 'simple');

  // Wi-Fi passwords
  let wifiList = $state<WifiProfileSecret[]>([]);
  let wifiLoading = $state(false);
  let wifiLoaded = $state(false);
  let revealed = $state<Record<string, boolean>>({});

  // DNS bench & public IP & repair
  let dnsResults = $derived(taskStore.dnsResults);
  let dnsBenching = $derived(taskStore.dnsBenching);
  let targetAlias = $state('');
  let pubIp = $state<PublicIpInfo | null>(null);
  let pubIpLoading = $state(false);
  let repairBusy = $state(false);
  let confirmRepair = $state<'winsock_reset' | 'ip_reset' | null>(null);

  // Live traffic (strictly active ONLY while mode === 'traffic'!)
  let selectedNic = $state('');
  let lastSample = $state<TrafficSample | null>(null);
  let rxRate = $state(0);
  let txRate = $state(0);
  let rxHistory = $state<number[]>([]);
  let txHistory = $state<number[]>([]);
  let connections = $state<ActiveNetConnection[]>([]);
  let connQuery = $state('');
  let showConns = $state(true);
  let trafficTimer: ReturnType<typeof setInterval> | null = null;
  let tickCount = 0;

  let activeAdapters = $derived(adapters.filter((a) => a.status.toLowerCase() === 'up' || a.ipv4.length > 0));
  let filteredConns = $derived.by(() => {
    const q = connQuery.trim().toLowerCase();
    if (!q) return connections;
    return connections.filter(
      (c) =>
        c.processName.toLowerCase().includes(q) ||
        c.remoteAddr.toLowerCase().includes(q) ||
        String(c.pid).includes(q),
    );
  });

  $effect(() => {
    if (!targetAlias && activeAdapters.length > 0) {
      targetAlias = activeAdapters[0].name;
    }
  });

  $effect(() => {
    if (mode === 'wifi' && appStore.inTauri && !wifiLoaded && !wifiLoading) {
      void loadWifi();
    }
  });

  $effect(() => {
    if (mode === 'traffic' && appStore.inTauri) {
      startTrafficLoop();
      return () => stopTrafficLoop();
    } else {
      stopTrafficLoop();
    }
  });

  onDestroy(() => stopTrafficLoop());

  function stopTrafficLoop() {
    if (trafficTimer) {
      clearInterval(trafficTimer);
      trafficTimer = null;
    }
  }

  function startTrafficLoop() {
    stopTrafficLoop();
    lastSample = null;
    rxHistory = [];
    txHistory = [];
    tickCount = 0;
    void pollTraffic(true);
    trafficTimer = setInterval(() => {
      tickCount++;
      void pollTraffic(tickCount % 3 === 0);
    }, 1500);
  }

  async function pollTraffic(withConns: boolean) {
    try {
      const sample = await api.sampleNetworkTraffic(withConns && showConns);
      if (withConns && showConns) {
        connections = sample.connections;
      }
      if (!selectedNic && sample.interfaces.length > 0) {
        selectedNic = sample.interfaces[0].alias;
      }
      if (lastSample) {
        const dt = Math.max(0.2, (sample.timestampMs - lastSample.timestampMs) / 1000);
        const curIf = sample.interfaces.find((i) => i.alias === selectedNic) ?? sample.interfaces[0];
        const prevIf = lastSample.interfaces.find((i) => i.alias === curIf?.alias);
        if (curIf && prevIf) {
          const dRx = Math.max(0, curIf.inOctets - prevIf.inOctets) / dt;
          const dTx = Math.max(0, curIf.outOctets - prevIf.outOctets) / dt;
          rxRate = dRx;
          txRate = dTx;
          rxHistory = [...rxHistory.slice(-29), dRx];
          txHistory = [...txHistory.slice(-29), dTx];
        }
      }
      lastSample = sample;
    } catch {
      // ignore transient sampling error
    }
  }

  function buildPolyline(vals: number[], maxVal: number): string {
    if (vals.length < 2) return '';
    const w = 360;
    const h = 80;
    return vals
      .map((v, idx) => {
        const x = (idx / 29) * w;
        const y = h - Math.min(1, v / maxVal) * (h - 8) - 4;
        return `${x.toFixed(1)},${y.toFixed(1)}`;
      })
      .join(' ');
  }

  let chartMax = $derived(
    Math.max(1024 * 64, ...rxHistory, ...txHistory) * 1.15,
  );

  async function loadWifi() {
    wifiLoading = true;
    try {
      wifiList = await api.listWifiPasswords();
      wifiLoaded = true;
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      wifiLoading = false;
    }
  }

  async function copyText(txt: string, label: string) {
    try {
      await navigator.clipboard.writeText(txt);
      appStore.pushToast('ok', `已复制${label}`);
    } catch {
      appStore.pushToast('warn', '复制失败，请手动选中复制');
    }
  }

  async function runDnsBench() {
    await taskStore.runDnsBench();
  }

  async function fetchPublicIp() {
    pubIpLoading = true;
    try {
      pubIp = await api.queryPublicIp();
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      pubIpLoading = false;
    }
  }

  async function runRepair(op: 'dhcp_renew' | 'winsock_reset' | 'ip_reset') {
    confirmRepair = null;
    repairBusy = true;
    appStore.busyLabel = '正在执行网络修复…';
    try {
      const res = await api.executeAction('network.repair', { op });
      appStore.pushToast('ok', res.message);
      await Promise.all([appStore.refreshElevation(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      repairBusy = false;
      appStore.busyLabel = null;
    }
  }
</script>

{#if mode === 'wifi'}
  <div class="rounded-xl border border-border bg-panel p-4 space-y-3">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div>
        <h3 class="flex items-center gap-2 text-[14px] font-semibold text-ink">
          <Wifi size={15} class="text-accent" />
          已保存的 Wi-Fi 密码（{wifiList.length} 个）
        </h3>
        <p class="text-[12px] text-ink-subtle">
          读取本机连过的无线网络密码（默认打码保护，点眼睛图标查看或一键复制）。
        </p>
      </div>
      <button
        type="button"
        onclick={loadWifi}
        disabled={wifiLoading}
        class="flex items-center gap-1 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12px] text-ink hover:border-border-strong cursor-pointer"
      >
        <RefreshCw size={13} class={wifiLoading ? 'animate-spin' : ''} />
        <span>刷新</span>
      </button>
    </div>

    {#if wifiLoading}
      <div class="py-10 text-center text-[13px] text-ink-subtle">正在读取本机 Wi-Fi 配置文件…</div>
    {:else if wifiList.length === 0}
      <div class="rounded-lg border border-dashed border-border py-10 text-center text-[13px] text-ink-subtle">
        未检测到已保存的 Wi-Fi 记录（如果只插过有线网或无线服务未启动则为空）。
      </div>
    {:else}
      <div class="grid gap-2.5 md:grid-cols-2">
        {#each wifiList as w (w.ssid)}
          <div class="flex items-center justify-between gap-3 rounded-lg border border-border bg-surface/50 p-3">
            <div class="min-w-0 space-y-1">
              <div class="truncate text-[13.5px] font-semibold text-ink">{w.ssid}</div>
              <div class="text-[11px] text-ink-subtle">
                {w.auth}{!isSimple && w.cipher ? ` · ${w.cipher}` : ''}
              </div>
              {#if w.password}
                <div class="font-mono text-[12.5px] text-accent">
                  {revealed[w.ssid] ? w.password : '••••••••••••'}
                </div>
              {:else}
                <div class="text-[11.5px] text-ink-subtle">{w.note || '无密码'}</div>
              {/if}
            </div>
            {#if w.password}
              <div class="flex shrink-0 items-center gap-1.5">
                <button
                  type="button"
                  onclick={() => (revealed = { ...revealed, [w.ssid]: !revealed[w.ssid] })}
                  class="rounded-md border border-border bg-panel p-1.5 text-ink-muted hover:text-ink cursor-pointer"
                  title={revealed[w.ssid] ? '隐藏密码' : '显示明文密码'}
                >
                  {#if revealed[w.ssid]}<EyeOff size={13.5} />{:else}<Eye size={13.5} />{/if}
                </button>
                <button
                  type="button"
                  onclick={() => void copyText(w.password!, `「${w.ssid}」密码`)}
                  class="rounded-md border border-border bg-panel p-1.5 text-ink-muted hover:text-accent cursor-pointer"
                  title="复制密码"
                >
                  <Copy size={13.5} />
                </button>
              </div>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </div>

{:else if mode === 'diag'}
  <div class="space-y-4">
    <div role="group" aria-label="网络诊断" class="inline-flex max-w-full flex-wrap gap-1 rounded-2xl border border-border bg-panel p-1">
      {#each tools as tool (tool.id)}
        <button type="button" aria-pressed={diagnostic === tool.id}
          onclick={() => { diagnostic = tool.id; appStore.syncCurrentTab('network', diagnostic); }}
          class="cursor-pointer rounded-xl px-4 py-2 text-[13px] font-medium transition-colors {diagnostic === tool.id ? 'bg-accent-soft text-accent' : 'text-ink-muted hover:bg-surface hover:text-ink'}"
        >
          {tool.label}
        </button>
      {/each}
    </div>
    {#if diagnostic === 'speed'}
      <SpeedTestPanel />
    {:else if diagnostic === 'diag-dns'}
    <div class="rounded-xl border border-border bg-panel p-4 space-y-3">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h3 class="flex items-center gap-2 text-[14px] font-semibold text-ink">
            <Gauge size={15} class="text-accent" />
            常用公共 DNS 延迟测速
          </h3>
          <p class="text-[12px] text-ink-subtle">
            并发发送真实 UDP DNS 查询，找出当前网络解析最快的 DNS，可一键应用到指定网卡。
          </p>
        </div>
        <div class="flex items-center gap-2">
          {#if activeAdapters.length > 0 && onApplyDns}
            <select
              bind:value={targetAlias}
              class="rounded-lg border border-border bg-surface px-2.5 py-1.5 text-[12px] text-ink"
            >
              {#each activeAdapters as ad (ad.name)}
                <option value={ad.name}>{ad.name}</option>
              {/each}
            </select>
          {/if}
          <button
            type="button"
            onclick={runDnsBench}
            disabled={dnsBenching}
            class="flex items-center gap-1.5 rounded-lg bg-accent px-3.5 py-1.5 text-[12.5px] font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
          >
            <Gauge size={13.5} />
            <span>{dnsBenching ? '正在测试…' : '测试 DNS 延迟'}</span>
          </button>
        </div>
      </div>

      {#if dnsResults.length > 0}
        <div class="divide-y divide-border overflow-hidden rounded-lg border border-border">
          {#each dnsResults as d, idx (d.primary)}
            <div class="flex flex-wrap items-center justify-between gap-3 px-3.5 py-2.5">
              <div class="min-w-0">
                <div class="flex items-center gap-2">
                  <span class="text-[13px] font-medium text-ink">{d.label}</span>
                  {#if idx === 0 && d.reachable}
                    <span class="rounded-full bg-ok/15 px-2 py-0.5 text-[10px] font-medium text-ok">最快推荐</span>
                  {/if}
                  {#if d.reachable}
                    <span class="rounded bg-surface px-1.5 py-0.5 font-mono text-[11px] font-semibold text-accent ring-1 ring-border">
                      平均 {d.avgMs} ms{!isSimple && d.minMs !== null ? ` (最低 ${d.minMs}ms)` : ''}
                    </span>
                  {:else}
                    <span class="rounded bg-danger/15 px-1.5 py-0.5 text-[11px] text-danger">超时/不可达</span>
                  {/if}
                </div>
                <div class="text-[11.5px] text-ink-subtle">
                  {d.desc}
                  {#if !isSimple}
                    · <code class="font-mono">{d.primary} / {d.secondary}</code>
                  {/if}
                </div>
              </div>
              {#if onApplyDns && targetAlias && d.reachable}
                <button
                  type="button"
                  onclick={() => void onApplyDns?.(targetAlias, [d.primary, d.secondary])}
                  class="rounded-md border border-accent/40 bg-accent-soft px-2.5 py-1 text-[12px] text-accent hover:bg-accent hover:text-white cursor-pointer"
                >
                  设为当前 DNS
                </button>
              {/if}
            </div>
          {/each}
        </div>
      {/if}
    </div>

    {:else if diagnostic === 'diag-ip'}
      <div class="rounded-xl border border-border bg-panel p-4 space-y-3">
        <div class="flex items-center justify-between">
          <div>
            <h3 class="flex items-center gap-2 text-[14px] font-semibold text-ink">
              <Globe size={15} class="text-accent" />
              公网出口 IP 查询
            </h3>
            <p class="text-[12px] text-ink-subtle">按需点击才联网查询，平时不产生任何外部请求。</p>
          </div>
          <button
            type="button"
            onclick={fetchPublicIp}
            disabled={pubIpLoading}
            class="rounded-lg border border-border bg-surface px-3 py-1.5 text-[12px] text-ink hover:border-accent cursor-pointer"
          >
            {pubIpLoading ? '查询中…' : '立即查询'}
          </button>
        </div>
        {#if pubIp}
          <div class="flex items-center justify-between rounded-lg border border-border bg-surface/60 p-3">
            <div>
              <div class="font-mono text-[16px] font-semibold text-ink">{pubIp.ip}</div>
              <div class="text-[12px] text-ink-subtle">
                {pubIp.location || '未知归属地'}{!isSimple ? ` · 来源 ${pubIp.source}` : ''}
              </div>
            </div>
            <button
              type="button"
              onclick={() => void copyText(pubIp!.ip, '公网 IP')}
              class="rounded-md border border-border bg-panel p-1.5 text-ink-muted hover:text-ink cursor-pointer"
            >
              <Copy size={13.5} />
            </button>
          </div>
        {/if}
      </div>
    {:else}
      <div class="rounded-xl border border-border bg-panel p-4 space-y-3">
        <div>
          <h3 class="flex items-center gap-2 text-[14px] font-semibold text-ink">
            <RotateCcw size={15} class="text-warn" />
            断网 / 代理残留一键修复
          </h3>
          <p class="text-[12px] text-ink-subtle">
            遇到上不了网、代理关掉后网页打不开时，按顺序尝试下面三项。
          </p>
        </div>
        <div class="flex flex-wrap gap-2">
          <button
            type="button"
            onclick={() => void runRepair('dhcp_renew')}
            disabled={repairBusy}
            class="rounded-lg border border-border bg-surface px-3 py-1.5 text-[12px] text-ink hover:border-accent disabled:opacity-50 cursor-pointer"
          >
            1. DHCP 重新获取 IP
          </button>
          <button
            type="button"
            onclick={() => (confirmRepair = 'winsock_reset')}
            disabled={repairBusy}
            class="rounded-lg border border-warn/40 bg-warn/10 px-3 py-1.5 text-[12px] text-warn hover:bg-warn hover:text-white disabled:opacity-50 cursor-pointer"
          >
            2. 重置 Winsock 协议栈
          </button>
          <button
            type="button"
            onclick={() => (confirmRepair = 'ip_reset')}
            disabled={repairBusy}
            class="rounded-lg border border-danger/40 bg-danger/10 px-3 py-1.5 text-[12px] text-danger hover:bg-danger hover:text-white disabled:opacity-50 cursor-pointer"
          >
            3. 重置 TCP/IP
          </button>
        </div>
      </div>
    {/if}
  </div>

{:else}
  <!-- Live Traffic Monitor (ONLY polls while this tab is mounted!) -->
  <div class="rounded-xl border border-border bg-panel p-4 space-y-4">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div>
        <h3 class="flex items-center gap-2 text-[14px] font-semibold text-ink">
          <Activity size={15} class="text-ok" />
          实时网速与活动连接（仅打开本页时采样）
        </h3>
        <p class="text-[12px] text-ink-subtle">
          切换到其他标签页或关闭窗口时会自动停止采样，保持零后台 CPU 占用。
        </p>
      </div>
      {#if lastSample && lastSample.interfaces.length > 0}
        <select
          bind:value={selectedNic}
          onchange={() => {
            rxHistory = [];
            txHistory = [];
            rxRate = 0;
            txRate = 0;
          }}
          class="rounded-lg border border-border bg-surface px-3 py-1.5 text-[12px] text-ink"
        >
          {#each lastSample.interfaces as iface (iface.alias)}
            <option value={iface.alias}>
              {iface.alias} {iface.isUp ? '(已连接)' : '(离线)'}
            </option>
          {/each}
        </select>
      {/if}
    </div>

    <div class="grid gap-3 md:grid-cols-3">
      <div class="rounded-lg border border-border bg-surface/60 p-3">
        <div class="text-[11px] text-ink-subtle">↓ 实时下载速率</div>
        <div class="mt-1 font-mono text-[20px] font-semibold text-accent">
          {formatBytes(Math.round(rxRate))}/s
        </div>
      </div>
      <div class="rounded-lg border border-border bg-surface/60 p-3">
        <div class="text-[11px] text-ink-subtle">↑ 实时上传速率</div>
        <div class="mt-1 font-mono text-[20px] font-semibold text-ok">
          {formatBytes(Math.round(txRate))}/s
        </div>
      </div>
      <div class="rounded-lg border border-border bg-surface/60 p-3">
        <div class="text-[11px] text-ink-subtle">累计吞吐（本次开机）</div>
        {#if lastSample}
          {@const cur = lastSample.interfaces.find((i) => i.alias === selectedNic) ?? lastSample.interfaces[0]}
          <div class="mt-1 font-mono text-[12.5px] text-ink">
            ↓ {cur ? formatBytes(cur.inOctets) : '—'} · ↑ {cur ? formatBytes(cur.outOctets) : '—'}
          </div>
        {:else}
          <div class="mt-1 text-[12px] text-ink-subtle">采样中…</div>
        {/if}
      </div>
    </div>

    <!-- Lightweight SVG Sparkline -->
    <div class="rounded-lg border border-border bg-surface/40 p-3">
      <div class="mb-1 flex items-center justify-between text-[11px] text-ink-subtle">
        <span>最近 45 秒吞吐曲线（<span class="text-accent">蓝=下载</span> / <span class="text-ok">绿=上传</span>）</span>
        <span class="font-mono">峰值刻度：{formatBytes(Math.round(chartMax))}/s</span>
      </div>
      <svg viewBox="0 0 360 80" class="h-24 w-full" preserveAspectRatio="none">
        <line x1="0" y1="40" x2="360" y2="40" stroke="currentColor" stroke-opacity="0.1" stroke-dasharray="3 3" />
        {#if rxHistory.length >= 2}
          <polyline
            fill="none"
            stroke="#1094f8"
            stroke-width="2"
            points={buildPolyline(rxHistory, chartMax)}
          />
        {/if}
        {#if txHistory.length >= 2}
          <polyline
            fill="none"
            stroke="#22c55e"
            stroke-width="1.8"
            points={buildPolyline(txHistory, chartMax)}
          />
        {/if}
      </svg>
    </div>

    <!-- Active TCP connections -->
    <div class="space-y-2">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <label class="flex items-center gap-2 text-[12.5px] font-medium text-ink cursor-pointer">
          <input type="checkbox" bind:checked={showConns} class="h-3.5 w-3.5 accent-accent" />
          <span>当前活动 TCP 连接（{connections.length} 条）</span>
        </label>
        <input
          bind:value={connQuery}
          type="text"
          placeholder="搜索进程名 / 远程 IP…"
          class="w-48 rounded-lg border border-border bg-surface px-2.5 py-1 text-[12px] text-ink outline-none focus:border-accent"
        />
      </div>
      {#if showConns}
        <div class="max-h-72 overflow-y-auto divide-y divide-border rounded-lg border border-border text-[11.5px]">
          {#each filteredConns as c (`${c.localAddr}-${c.remoteAddr}-${c.pid}`)}
            <div class="flex items-center justify-between gap-2 px-3 py-1.5">
              <div class="min-w-0 flex-1 truncate">
                <span class="font-medium text-ink">{c.processName}</span>
                {#if !isSimple}
                  <code class="ml-1.5 font-mono text-[10.5px] text-ink-subtle">PID {c.pid}</code>
                {/if}
              </div>
              <code class="truncate font-mono text-ink-muted">{c.remoteAddr}</code>
              <span class="shrink-0 rounded bg-ok/10 px-1.5 py-0.5 text-[10px] text-ok">{c.state}</span>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  </div>
{/if}

{#if confirmRepair}
  <div data-qs-busy class="fixed inset-0 z-50 flex items-center justify-center bg-black/45 p-4 backdrop-blur-[2px]">
    <div class="w-full max-w-md rounded-xl border border-border-strong bg-panel p-5 shadow-2xl space-y-3">
      <h4 class="text-[14.5px] font-semibold text-warn">
        确认执行「{confirmRepair === 'winsock_reset' ? '重置 Winsock 协议栈' : '重置 TCP/IP'}」？
      </h4>
      <p class="text-[12.5px] text-ink-muted leading-relaxed">
        该操作需要管理员权限并会重置 Windows 网络底层配置（常用于修复代理异常/无法上网），执行后<strong>需要重启电脑</strong>才能完全生效，且不可自动撤销。
      </p>
      <div class="flex justify-end gap-2 pt-1">
        <button
          type="button"
          onclick={() => (confirmRepair = null)}
          class="rounded-lg border border-border bg-surface px-3.5 py-1.5 text-[12.5px] text-ink cursor-pointer"
        >
          取消
        </button>
        <button
          type="button"
          onclick={() => confirmRepair && void runRepair(confirmRepair)}
          class="rounded-lg bg-warn px-3.5 py-1.5 text-[12.5px] font-medium text-white cursor-pointer"
        >
          确认执行
        </button>
      </div>
    </div>
  </div>
{/if}
