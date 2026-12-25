<script lang="ts">
  import { onMount } from 'svelte';
  import {
    Activity,
    AlertTriangle,
    ArrowDown,
    ArrowUp,
    Clock,
    Gauge,
    History,
    Info,
    Loader2,
    Network,
    Play,
    RefreshCw,
    Shield,
    Trash2,
    Wifi,
  } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { formatBytes } from '../../lib/format';
  import { appStore } from '../../lib/stores/app.svelte';
  import { taskStore } from '../../lib/stores/tasks.svelte';
  import type { ActiveNetRouteInfo, SpeedTestNode } from '../../lib/types';

  let nodes = $state<SpeedTestNode[]>([]);
  let activeRoute = $state<ActiveNetRouteInfo | null>(null);
  let routeLoading = $state(false);
  let showGuide = $state(false);

  let selectedNode = $derived(taskStore.speedSelectedNode);
  let durationSecs = $derived(taskStore.speedDurationSecs);
  let running = $derived(taskStore.speedRunning);
  let history = $derived(taskStore.speedHistory);
  let selectedId = $state<string | null>(null);
  let latest = $derived(history.find(item => item.id === selectedId) ?? taskStore.speedLatest);
  let viewingHistory = $derived(latest && latest.id !== taskStore.speedLatest?.id);

  let isSimple = $derived(appStore.settings.uiMode === 'simple');
  let currentNodeMeta = $derived(nodes.find((n) => n.id === selectedNode) ?? null);

  let chartPath = $derived.by(() => {
    const pts = latest?.samplesMbps ?? [];
    if (pts.length < 2) return { line: '', area: '', maxVal: 100 };
    const maxVal = Math.max(10, ...pts) * 1.15;
    const w = 520;
    const h = 92;
    const coords = pts.map((v, i) => {
      const x = (i / (pts.length - 1)) * w;
      const y = h - (v / maxVal) * (h - 8) - 4;
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    });
    const line = `M ${coords.join(' L ')}`;
    const area = `${line} L ${w},${h} L 0,${h} Z`;
    return { line, area, maxVal };
  });

  async function refreshRoute(force = false) {
    if (!appStore.inTauri) return;
    routeLoading = true;
    try {
      activeRoute = await api.getActiveNetRoute(force);
    } catch {
      // Ignore quietly
    } finally {
      routeLoading = false;
    }
  }

  onMount(async () => {
    if (!appStore.inTauri) return;
    try {
      const [n, h] = await Promise.all([
        api.listSpeedtestNodes(),
        api.listSpeedtestHistory(),
      ]);
      nodes = n;
      taskStore.speedHistory = h;
      if (h.length > 0 && !taskStore.speedLatest) taskStore.speedLatest = h[0];
    } catch {
      // Ignore quietly
    }
    void refreshRoute();
  });

  async function startTest() {
    if (!appStore.inTauri || taskStore.speedRunning) return;
    selectedId = null;
    void refreshRoute();
    await taskStore.startSpeedTest();
  }

  async function clearHist() {
    if (!appStore.inTauri) return;
    try {
      await api.clearSpeedtestHistory();
      taskStore.speedHistory = [];
      selectedId = null;
      taskStore.speedLatest = null;
      appStore.pushToast('ok', '已清空测速历史记录');
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  function connBadgeText(kind?: string | null): string {
    switch (kind) {
      case 'ethernet':
        return '网线';
      case 'wifi':
        return 'Wi-Fi';
      case 'vpn':
        return 'VPN/代理';
      default:
        return '';
    }
  }
</script>

<section class="rounded-xl border border-border bg-panel p-5">
  <div class="flex flex-wrap items-start justify-between gap-3">
    <div class="space-y-1">
      <div class="flex flex-wrap items-center gap-2">
        <Gauge class="h-4.5 w-4.5 text-accent" />
        <h3 class="text-[15px] font-semibold text-ink">
          {isSimple ? '测试当前网络连接' : '宽带测速 · 4 路并发 HTTPS 流式探测'}
        </h3>
        <span class="rounded-full bg-accent-soft px-2 py-0.5 text-[10.5px] font-medium text-accent">
          仅手动触发
        </span>
        <button
          type="button"
          onclick={() => (showGuide = !showGuide)}
          class="inline-flex items-center gap-1 rounded-full border border-border bg-surface px-2 py-0.5 text-[10.5px] text-ink-subtle transition hover:border-accent/50 hover:text-accent cursor-pointer"
        >
          <Info class="h-3 w-3" />
          <span>{showGuide ? '收起原理说明' : '为什么有测速服务器？'}</span>
        </button>
      </div>
      <p class="text-[12px] text-ink-subtle">
        {#if isSimple}
          点击开始后会消耗网络流量，测试数据不会保存到磁盘。
        {:else}
          向白名单镜像/CDN 发起 4 路并发流式 GET（单次硬上限 600 MB，零落盘），自动遵循系统代理设置。
        {/if}
      </p>
    </div>

    <button
      type="button"
      onclick={startTest}
      disabled={running || !appStore.inTauri}
      class="inline-flex items-center gap-2 rounded-lg bg-accent px-4 py-2 text-[13px] font-medium text-white shadow-sm transition hover:brightness-110 disabled:opacity-60 cursor-pointer"
    >
      {#if running}
        <Loader2 class="h-4 w-4 animate-spin" />
        <span>正在测速（约 {durationSecs + 2} 秒）…</span>
      {:else}
        <Play class="h-4 w-4" />
        <span>开始测速</span>
      {/if}
    </button>
  </div>

  {#if showGuide}
    <div class="mt-3 rounded-lg border border-accent/30 bg-accent-soft/30 px-3.5 py-2.5 text-[12px] leading-relaxed text-ink">
      <p>
        <strong>测速原理：</strong>测的确实是你连的这根<strong>网线 / Wi-Fi → 路由器 → 你家宽带</strong>。但网速没法凭空自测——就像测家里的水管每秒能出多少水，对面必须有个<strong>“大水塔”（测速服务器）</strong>往你这边放水。
      </p>
      <ul class="mt-1.5 list-disc space-y-0.5 pl-4 text-[11.5px] text-ink-subtle">
        <li><strong>本地协商速率</strong>（下方显示）：仅代表「电脑 ↔ 路由器」这一段硬件上限（例如网线 2.5 Gbps / 1 Gbps，若变成 100 Mbps 说明网线或网口降速了）。</li>
        <li><strong>宽带下载速度</strong>：从对面服务器拉数据算出来的真实网速。部分服务器会限速（如阿里云对部分家宽限 ~8 Mbps），所以<strong>以跑得最高的国内节点为准</strong>；Cloudflare 在海外，用于测跨境/代理速度。</li>
      </ul>
    </div>
  {/if}

  <!-- Active Internet Connection Detector (Ethernet vs Wi-Fi vs VPN, strictly local read-only) -->
  <div class="mt-3.5 rounded-xl border border-border bg-surface/70 px-4 py-3">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div class="flex flex-wrap items-center gap-2.5">
        {#if activeRoute?.kind === 'ethernet'}
          <span class="flex h-8 w-8 items-center justify-center rounded-lg bg-ok/15 text-ok">
            <Network class="h-4.5 w-4.5" />
          </span>
        {:else if activeRoute?.kind === 'wifi'}
          <span class="flex h-8 w-8 items-center justify-center rounded-lg bg-accent-soft text-accent">
            <Wifi class="h-4.5 w-4.5" />
          </span>
        {:else if activeRoute?.kind === 'vpn'}
          <span class="flex h-8 w-8 items-center justify-center rounded-lg bg-warn/15 text-warn">
            <Shield class="h-4.5 w-4.5" />
          </span>
        {:else}
          <span class="flex h-8 w-8 items-center justify-center rounded-lg bg-surface text-ink-subtle ring-1 ring-border">
            <AlertTriangle class="h-4.5 w-4.5" />
          </span>
        {/if}

        <div class="space-y-0.5">
          <div class="flex flex-wrap items-center gap-2">
            <span class="text-[11.5px] text-ink-subtle">当前上网方式：</span>
            {#if activeRoute}
              <span class="rounded-full px-2.5 py-0.5 text-[11.5px] font-semibold {activeRoute.kind === 'ethernet'
                ? 'bg-ok/15 text-ok'
                : activeRoute.kind === 'wifi'
                  ? 'bg-accent-soft text-accent'
                  : activeRoute.kind === 'vpn'
                    ? 'bg-warn/15 text-warn'
                    : 'bg-danger/15 text-danger'}">
                {activeRoute.kindLabel}
              </span>
              {#if activeRoute.wifiSsid}
                <span class="text-[12.5px] font-medium text-ink">
                  「{activeRoute.wifiSsid}」
                  {#if activeRoute.wifiSignalPct !== null}
                    <span class="font-mono text-[11.5px] {activeRoute.wifiSignalPct >= 70 ? 'text-ok' : activeRoute.wifiSignalPct >= 50 ? 'text-warn' : 'text-danger'}">
                      信号 {activeRoute.wifiSignalPct}%
                    </span>
                  {/if}
                  {#if activeRoute.wifiStandard}
                    <span class="text-[11px] text-ink-subtle">· {activeRoute.wifiStandard}</span>
                  {/if}
                </span>
              {/if}
              {#if activeRoute.linkSpeed && activeRoute.kind !== 'offline'}
                <span class="rounded-md bg-panel px-2 py-0.5 font-mono text-[11.5px] text-ink ring-1 ring-border" title="电脑到路由器的本地硬件连接上限，不是运营商宽带套餐速率">
                  电脑↔路由：{activeRoute.linkSpeed}
                </span>
              {/if}
              {#if activeRoute.underlyingLabel}
                <span class="rounded-full bg-warn/15 px-2 py-0.5 text-[10.5px] font-medium text-warn">
                  {activeRoute.underlyingLabel}
                </span>
              {:else if activeRoute.proxyEnabled}
                <span class="rounded-full bg-warn/15 px-2 py-0.5 text-[10.5px] font-medium text-warn">
                  已开系统代理{!isSimple && activeRoute.proxyServer ? ` (${activeRoute.proxyServer})` : ''}
                </span>
              {/if}
            {:else}
              <span class="text-[12px] text-ink-subtle">正在检测默认网络出口…</span>
            {/if}
          </div>

          {#if activeRoute && activeRoute.kind !== 'offline'}
            <div class="text-[11px] text-ink-subtle">
              <span>{activeRoute.adapterName}</span>
              {#if !isSimple && activeRoute.adapterDesc}
                <span> ({activeRoute.adapterDesc})</span>
              {/if}
              {#if activeRoute.ipv4}
                <span class="font-mono"> · IP {activeRoute.ipv4}</span>
              {/if}
            </div>
          {/if}
        </div>
      </div>

      <button
        type="button"
        onclick={() => void refreshRoute(true)}
        disabled={routeLoading}
        class="inline-flex items-center gap-1 rounded-md border border-border bg-panel px-2.5 py-1 text-[11px] text-ink-subtle hover:text-ink cursor-pointer"
        title="插拔网线或切换 Wi-Fi 后点此重新检测（纯本地读取，不联网）"
      >
        <RefreshCw class="h-3 w-3 {routeLoading ? 'animate-spin' : ''}" />
        <span>重新检测</span>
      </button>
    </div>

    {#if activeRoute?.warning}
      <div class="mt-2 flex items-start gap-1.5 rounded-md border border-warn/30 bg-warn/10 px-2.5 py-1.5 text-[11.5px] text-warn">
        <AlertTriangle class="mt-0.5 h-3.5 w-3.5 shrink-0" />
        <span>{activeRoute.warning}</span>
      </div>
    {/if}
  </div>

  <!-- Node & Duration Controls -->
  <div class="mt-3 flex flex-wrap items-center gap-3 rounded-lg border border-border bg-surface/60 px-3.5 py-2.5">
    <label class="flex items-center gap-2 text-[12px] text-ink">
      <span class="text-ink-subtle">{isSimple ? '对端测速服务器' : '测速节点'}</span>
      <select
        bind:value={taskStore.speedSelectedNode}
        disabled={running}
        class="rounded-md border border-border bg-panel px-2.5 py-1 text-[12px] text-ink outline-none focus:border-accent"
      >
        {#each nodes as n (n.id)}
          <option value={n.id}>{n.label} [{n.region}]</option>
        {/each}
      </select>
    </label>

    {#if !isSimple}
      <label class="flex items-center gap-2 text-[12px] text-ink">
        <span class="text-ink-subtle">时长</span>
        <select
          bind:value={taskStore.speedDurationSecs}
          disabled={running}
          class="rounded-md border border-border bg-panel px-2 py-1 text-[12px] text-ink outline-none focus:border-accent"
        >
          <option value={4}>4 秒（省流量）</option>
          <option value={6}>6 秒（推荐）</option>
          <option value={10}>10 秒（更稳）</option>
        </select>
      </label>
    {/if}

    {#if selectedNode === 'cloudflare'}
      <label class="flex cursor-pointer items-center gap-1.5 text-[12px] text-ink select-none">
        <input
          type="checkbox"
          bind:checked={taskStore.speedIncludeUpload}
          disabled={running}
          class="h-3.5 w-3.5 accent-accent"
        />
        <span>同时测上传（4 MB）</span>
      </label>
    {/if}

    {#if currentNodeMeta}
      <span class="text-[11.5px] text-ink-subtle">{currentNodeMeta.desc}</span>
    {/if}
  </div>

  <!-- Result Dashboard -->
  {#if running}
    <div class="mt-4 flex flex-col items-center justify-center gap-2 rounded-xl border border-dashed border-accent/40 bg-accent-soft/30 py-8">
      <Loader2 class="h-6 w-6 animate-spin text-accent" />
      <p class="text-[13px] font-medium text-ink">
        正在通过「{activeRoute?.kindLabel ?? '当前网络'}」拉取 4 路并发测速流…
      </p>
      <p class="text-[11.5px] text-ink-subtle">请稍等数秒，测速期间建议暂不进行大文件下载以获得准确结果</p>
    </div>
  {:else if latest}
    <div class="mt-4 flex flex-wrap items-center gap-3 text-xs text-ink-muted">
      <span class="font-medium text-ink">{viewingHistory ? '历史结果' : '最近一次测速'}</span>
      <time>{latest.testedAt.slice(0, 16).replace('T',' ')}</time>
      {#if viewingHistory}
        <button type="button" class="cursor-pointer text-accent hover:underline" onclick={() => (selectedId = null)}>返回最新结果</button>
      {/if}
    </div>
    <div class="mt-4 grid grid-cols-2 gap-3 lg:grid-cols-4">
      <div class="rounded-xl border border-accent/30 bg-accent-soft/40 px-4 py-3">
        <div class="flex items-center gap-1.5 text-[11px] text-ink-subtle">
          <ArrowDown class="h-3.5 w-3.5 text-accent" />
          <span>下载速度</span>
        </div>
        <div class="mt-1 flex items-baseline gap-1.5">
          <span class="font-mono text-[24px] font-bold text-accent">
            {latest.downloadMbps.toFixed(1)}
          </span>
          <span class="text-[11.5px] text-ink-subtle">Mbps</span>
        </div>
        <div class="mt-0.5 text-[11.5px] font-medium text-ink">
          ≈ {latest.downloadMbPerSec.toFixed(1)} MB/秒
        </div>
      </div>

      <div class="rounded-xl border border-border bg-surface px-4 py-3">
        <div class="flex items-center gap-1.5 text-[11px] text-ink-subtle">
          <Activity class="h-3.5 w-3.5 text-ok" />
          <span>峰值 / 档位</span>
        </div>
        <div class="mt-1 font-mono text-[19px] font-semibold text-ink">
          {latest.downloadPeakMbps.toFixed(1)} <span class="text-[11px] font-normal text-ink-subtle">Mbps</span>
        </div>
        <div class="mt-0.5 text-[11.5px] font-medium text-ok">{latest.bandwidthTier}</div>
      </div>

      <div class="rounded-xl border border-border bg-surface px-4 py-3">
        <div class="flex items-center gap-1.5 text-[11px] text-ink-subtle">
          <Clock class="h-3.5 w-3.5 text-warn" />
          <span>延迟 / 抖动</span>
        </div>
        <div class="mt-1 font-mono text-[19px] font-semibold text-ink">
          {latest.latencyMs.toFixed(1)} <span class="text-[11px] font-normal text-ink-subtle">ms</span>
        </div>
        <div class="mt-0.5 text-[11px] text-ink-subtle">
          抖动 {latest.jitterMs.toFixed(1)} ms
        </div>
      </div>

      <div class="rounded-xl border border-border bg-surface px-4 py-3">
        <div class="flex items-center gap-1.5 text-[11px] text-ink-subtle">
          <ArrowUp class="h-3.5 w-3.5 text-ink-subtle" />
          <span>上传速度</span>
        </div>
        {#if latest.uploadMbps !== null}
          <div class="mt-1 font-mono text-[19px] font-semibold text-ink">
            {latest.uploadMbps.toFixed(1)} <span class="text-[11px] font-normal text-ink-subtle">Mbps</span>
          </div>
          <div class="mt-0.5 text-[11px] text-ink-subtle">
            ≈ {(latest.uploadMbPerSec ?? 0).toFixed(1)} MB/秒
          </div>
        {:else}
          <div class="mt-1 text-[13px] font-medium text-ink-subtle">未测上传</div>
          <div class="mt-0.5 text-[11px] text-ink-subtle">切 Cloudflare 可测上传</div>
        {/if}
      </div>
    </div>

    <div class="mt-3 rounded-lg border border-border bg-surface/50 px-3.5 py-2.5 text-[12px] text-ink">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <span class="flex flex-wrap items-center gap-2">
          {#if latest.connectionSummary}
            <span class="rounded bg-panel px-1.5 py-0.5 text-[10.5px] font-medium text-ink ring-1 ring-border">
              {latest.connectionSummary}
            </span>
          {/if}
          <span>{latest.friendlyVerdict}</span>
        </span>
        <span class="text-[11px] text-ink-subtle">
          {latest.nodeLabel}{#if !isSimple && latest.endpointHost} ({latest.endpointHost}){/if} · 消耗 {formatBytes(latest.downloadBytes)} · {latest.downloadSecs.toFixed(1)}s · {latest.testedAt}
        </span>
      </div>
      {#if latest.note}
        <p class="mt-1 text-[11.5px] text-warn">{latest.note}</p>
      {/if}
    </div>

    {#if chartPath.line}
      <div class="mt-3 rounded-lg border border-border bg-surface/40 px-3 py-2">
        <div class="mb-1 flex items-center justify-between text-[11px] text-ink-subtle">
          <span>下载速率波动曲线（每 0.3 秒采样）</span>
          <span class="font-mono">顶部刻度 {chartPath.maxVal.toFixed(0)} Mbps</span>
        </div>
        <svg viewBox="0 0 520 92" class="h-[88px] w-full overflow-visible" preserveAspectRatio="none">
          <path d={chartPath.area} fill="currentColor" class="text-accent/15" />
          <path d={chartPath.line} fill="none" stroke="currentColor" stroke-width="2" class="text-accent" />
        </svg>
      </div>
    {/if}
  {/if}

  <!-- Recent History -->
  {#if history.length > 0}
    <div class="mt-4 border-t border-border pt-3">
      <div class="mb-2 flex items-center justify-between">
        <span class="inline-flex items-center gap-1.5 text-[12px] font-medium text-ink-subtle">
          <History class="h-3.5 w-3.5" />
          <span>最近测速记录（最多保留 10 条）</span>
        </span>
        <button
          type="button"
          onclick={clearHist} disabled={running}
          class="inline-flex items-center gap-1 text-[11.5px] text-ink-subtle hover:text-danger cursor-pointer"
        >
          <Trash2 class="h-3 w-3" />
          <span>清空</span>
        </button>
      </div>
      <div class="grid gap-1.5 sm:grid-cols-2">
        {#each history.slice(0, 10) as h (h.id)}
          {@const ctag = connBadgeText(h.connectionKind)}
          <button
            type="button"
            disabled={running}
            aria-pressed={latest?.id === h.id}
            onclick={() => (selectedId = h.id)}
            class="flex items-center justify-between gap-2 rounded-lg border px-3 py-1.5 text-left text-[11.5px] transition cursor-pointer {latest?.id === h.id
              ? 'border-accent/50 bg-accent-soft/40'
              : 'border-border bg-surface/40 hover:bg-surface'}"
          >
            <span class="flex min-w-0 items-center gap-1.5 truncate text-ink">
              {#if ctag}
                <span class="shrink-0 rounded px-1.5 py-0.5 text-[10px] font-medium {h.connectionKind === 'ethernet'
                  ? 'bg-ok/15 text-ok'
                  : h.connectionKind === 'wifi'
                    ? 'bg-accent-soft text-accent'
                    : 'bg-warn/15 text-warn'}">
                  {ctag}
                </span>
              {/if}
              <span class="truncate">{h.nodeLabel} · {h.testedAt.slice(5, 16)}</span>
            </span>
            <span class="shrink-0 font-mono font-semibold text-accent">
              {h.downloadMbps.toFixed(0)} Mbps
              <span class="font-normal text-ink-subtle">({h.latencyMs.toFixed(0)}ms)</span>
            </span>
          </button>
        {/each}
      </div>
    </div>
  {/if}
</section>
