<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { onMount } from 'svelte';
  import { Activity, ChevronRight, Clock3, Flag, RefreshCw, Trash2 } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { formatTimestamp } from '../../lib/format';
  import { appStore } from '../../lib/stores/app.svelte';
  import type { CodexFinding, CodexProbe, CodexReport, CodexSample } from '../../lib/types';

  let report = $state<CodexReport | null>(null);
  let error = $state('');
  let busy = $state(false);
  let confirming = $state(false);
  let view = $state<'events' | 'checks'>('events');
  let requestId = 0;
  let latest = $derived(report?.recent[0]);
  let localEvents = $derived(report?.events.filter((event) => !event.web) ?? []);
  let hasLogData = $derived(report?.logsAvailable || localEvents.length > 0);
  let webCount = $derived((report?.events.length ?? 0) - localEvents.length);
  let retries = $derived(localEvents.reduce((sum, event) => sum + event.retries, 0));

  const findings: Record<CodexFinding, [string, string]> = {
    reachable: ['Codex 网页入口可达', '短请求已收到响应。若会话仍中断，可换节点复测，并检查代理的 WebSocket 空闲超时。'],
    proxy: ['优先检查系统代理', '检查本机代理端口、认证及分流规则，再用同一网络切换节点复测。'],
    network: ['多个站点同时失联', '检查本机网络、路由器和全局隧道。可用手机热点复测。'],
    overseas: ['海外链路疑似异常', '国内站点可达，海外对照和 Codex 连接异常。可换节点复测并核对分流。'],
    dns: ['域名解析失败', '检查系统 DNS 和代理的域名解析规则。'],
    tls: ['TLS 握手失败', '核对系统时间、证书和代理的 HTTPS 检查设置。'],
    official: ['OpenAI 报告 Codex 异常', '查看受影响的组件，核对使用的客户端和故障时间。'],
    gateway: ['服务或网关返回 5xx', '换节点复测并对照官方状态，网关和上游服务都可能产生此响应。'],
    access: ['网页入口返回访问限制', '查看 HTTP 状态码，核对浏览器访问、登录状态和限流提示。'],
    webSocket: ['WebSocket 请求中断', '网页入口可达，升级请求失败。检查代理的 WebSocket 支持和超时设置。'],
    route: ['Codex 访问路径异常', '检查 chatgpt.com 的分流规则，换节点或网络复测。'],
    limited: ['网页可达，对照信息不足', '展开采样查看各站响应，稍后再次检测。'],
  };
  const triggers = {
    manual: '手动检测',
    periodic: '定时检测',
    retry: '重试触发',
    web: '网页标记',
  };

  function time(seconds: number) {
    return formatTimestamp(new Date(seconds * 1000).toISOString());
  }

  function tone(finding: CodexFinding) {
    if (finding === 'reachable') return 'text-ok';
    if (finding === 'limited') return 'text-ink-muted';
    return 'text-warn';
  }

  function probeRows(sample: CodexSample) {
    const e = sample.evidence;
    const rows: [string, string, CodexProbe][] = [
      ['国内对照', 'www.baidu.com', e.domestic],
      ['海外对照', 'www.gstatic.com', e.overseas],
      ['网页入口', 'chatgpt.com/codex', e.web],
    ];
    if (e.withoutProxy) rows.push(['跳过系统代理', 'chatgpt.com/codex', e.withoutProxy]);
    if (e.websocket) rows.push(['匿名 WebSocket', 'chatgpt.com', e.websocket]);
    rows.push(['官方状态页', 'status.openai.com', e.status]);
    return rows;
  }

  function componentState(ok: boolean | null) {
    if (ok === null) return '未知';
    return ok ? '运行正常' : '异常';
  }

  async function refresh() {
    if (!appStore.inTauri) return;
    const id = ++requestId;
    try {
      const next = await api.getCodexReport();
      if (id !== requestId) return;
      report = next;
      error = next.error ?? '';
    } catch (err) {
      if (id === requestId) error = formatApiError(err);
    }
  }

  async function run(action: () => Promise<void>) {
    if (busy) return;
    busy = true;
    confirming = false;
    try {
      await action();
      await refresh();
    } catch (err) {
      error = formatApiError(err);
    } finally {
      busy = false;
    }
  }

  onMount(() => {
    if (!appStore.inTauri) return;
    const listener = listen('windeck://codex-check', () => void refresh());
    void refresh();
    // Also pick up new local log entries while periodic checks are off.
    const timer = setInterval(() => {
      if (!document.hidden && !busy) void refresh();
    }, 30_000);
    return () => {
      clearInterval(timer);
      void listener.then((dispose) => dispose());
    };
  });
</script>

{#snippet evidence(sample: CodexSample)}
  {@const e = sample.evidence}
  <div class="space-y-3 text-[12px] text-ink-muted">
    <div class="flex flex-wrap items-center gap-x-4 gap-y-1">
      <span>{e.systemProxy ? '系统代理已开启' : '系统代理已关闭'}</span>
      {#if e.localProxyOk !== null}
        <span class={e.localProxyOk ? 'text-ok' : 'text-danger'}>
          {e.localProxyOk ? '本机代理端口可达' : '本机代理端口连接失败'}
        </span>
      {/if}
      <span>{e.tun ? '检测到 TUN，跳过系统代理仍可能经过隧道' : '未识别到活动 TUN 网卡'}</span>
    </div>
    <div class="divide-y divide-border overflow-hidden rounded-xl border border-border bg-surface/50">
      {#each probeRows(sample) as [label, target, probe]}
        <div class="flex flex-wrap items-center justify-between gap-2 px-3 py-2">
          <div class="flex flex-wrap items-center gap-x-3">
            <span class="min-w-28 font-medium text-ink">{label}</span>
            <span class="font-mono text-[11px] text-ink-subtle">{target}</span>
          </div>
          <div class="flex items-center gap-3 font-mono tabular-nums">
            <span class={probe.error || probe.http === 407 || (probe.http ?? 0) >= 500 ? 'text-danger' : 'text-ink-muted'}>
              {probe.http !== null ? `HTTP ${probe.http}` : `WinHTTP ${probe.error}`}
            </span>
            <span class="w-20 text-right">{probe.ms} ms</span>
          </div>
        </div>
      {/each}
    </div>
    <div class="flex flex-wrap gap-x-4 gap-y-1">
      <span class="font-medium text-ink">OpenAI 组件状态</span>
      {#each [['桌面端', e.official.desktop], ['网页端', e.official.web], ['API', e.official.api]] as [label, ok]}
        <span class="inline-flex items-center gap-1.5">
          <span>{label}</span>
          <span class={ok === false ? 'text-warn' : ''}>{componentState(ok as boolean | null)}</span>
        </span>
      {/each}
    </div>
    {#if e.websocket}
      <p class="leading-relaxed text-ink-subtle">匿名握手只有 101 表示成功升级。401 或 403 仅表示收到了访问限制响应，无法验证登录后的长连接。</p>
    {/if}
  </div>
{/snippet}

<div class="space-y-4" data-qs-busy={confirming ? true : undefined}>
  <section class="rounded-2xl border border-border bg-panel">
    <header class="flex flex-wrap items-center justify-between gap-3 px-5 py-4">
      <div class="flex items-center gap-2.5">
        <Activity size={18} class="text-accent" />
        <h2 class="text-[15px] font-semibold text-ink">Codex 断联诊断</h2>
      </div>
      <div class="flex flex-wrap items-center gap-2 text-[12.5px]">
        <button type="button" disabled={!report || busy}
          onclick={() => { view = 'events'; void run(() => api.checkCodexNow(true)); }}
          class="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-border-strong bg-panel px-3 py-2 text-ink hover:bg-surface disabled:opacity-50">
          <Flag size={13} /><span>标记网页断联并检测</span>
        </button>
        <button type="button" disabled={!report || busy || report.checking}
          onclick={() => void run(() => api.checkCodexNow(false))}
          class="wd-btn-glass-pri inline-flex cursor-pointer items-center gap-1.5 rounded-lg px-3.5 py-2 font-semibold disabled:opacity-60">
          <RefreshCw size={13} class={report?.checking ? 'animate-spin' : ''} />
          <span>{report?.checking ? '正在检测…' : '立即检测'}</span>
        </button>
      </div>
    </header>
    <div class="flex items-center justify-between gap-4 border-t border-border px-5 py-3.5">
      <div class="space-y-1">
        <h3 class="text-[13px] font-medium text-ink">后台监测</h3>
        <p class="text-[12px] leading-relaxed text-ink-muted">约每分钟检测一次，遇到本机 Codex 响应流重试时加测。收起到托盘后继续运行。</p>
      </div>
      <button type="button" role="switch" aria-checked={report?.enabled ?? false} aria-label="后台监测"
        disabled={!report || busy}
        onclick={() => void run(() => api.setCodexMonitor(!report?.enabled))}
        class="wd-switch relative h-6 w-11 shrink-0 cursor-pointer rounded-full transition-colors disabled:opacity-50">
        <span class="absolute left-0.5 top-0.5 block h-5 w-5 rounded-full bg-white shadow transition-transform {report?.enabled ? 'translate-x-5' : ''}"></span>
      </button>
    </div>
    {#if !appStore.inTauri}
      <p class="border-t border-border px-5 py-3 text-[12px] text-ink-muted">请在 WinDeck 桌面端使用此功能。</p>
    {:else if error}
      <div role="alert" class="flex gap-3 border-t border-border px-5 py-3 text-[12px] text-danger">
        <span>{error}</span>
        <button type="button" class="cursor-pointer text-accent" onclick={() => void refresh()}>重新读取</button>
      </div>
    {:else if !report}
      <p class="px-5 pb-4 text-[12px] text-ink-muted">正在读取本机诊断记录…</p>
    {/if}
    {#if latest}
      <details class="group border-t border-border px-5 py-3.5">
        <summary class="flex cursor-pointer list-none items-center gap-3">
          <div class="min-w-0 flex-1 space-y-1">
            <div class="flex flex-wrap items-center gap-x-3 gap-y-1">
              <h3 class="text-[14px] font-semibold {tone(latest.finding)}">{findings[latest.finding][0]}</h3>
              <span class="text-[11px] text-ink-subtle">{triggers[latest.trigger]}</span>
              <time class="font-mono text-[11px] tabular-nums text-ink-subtle">{time(latest.at)}</time>
            </div>
            <p class="text-[12px] leading-relaxed text-ink-muted">{findings[latest.finding][1]}</p>
          </div>
          <span class="text-[12px] text-accent">检测详情</span>
          <ChevronRight size={14} class="text-ink-subtle transition-transform group-open:rotate-90" />
        </summary>
        <div class="pt-3">{@render evidence(latest)}</div>
      </details>
    {:else}
      <p class="border-t border-border px-5 py-3 text-[12px] leading-relaxed text-ink-muted">检测会访问百度、Google 静态服务、ChatGPT 和 OpenAI 状态页。系统代理开启时会额外跳过该代理对照访问 Codex 网页。</p>
    {/if}
  </section>

  {#if report}
    <section class="overflow-hidden rounded-2xl border border-border bg-panel">
      <div class="flex flex-wrap items-center justify-between gap-2 px-5 pt-4">
        <h3 class="inline-flex items-center gap-2 text-[13.5px] font-semibold text-ink">
          <Clock3 size={15} class="text-ink-muted" /><span>近 24 小时</span>
        </h3>
        {#if report.total > 0}
          <div class="flex flex-wrap items-center gap-3 text-[11.5px] text-ink-muted">
            {#if confirming}
              <span>清除 WinDeck 检测记录和网页标记？</span>
              <button type="button" class="cursor-pointer" onclick={() => (confirming = false)}>取消</button>
              <button type="button" class="cursor-pointer text-danger" onclick={() => void run(api.clearCodexHistory)}>确认清除</button>
            {:else}
              <button type="button" disabled={busy || report.checking} class="inline-flex cursor-pointer items-center gap-1.5 hover:text-danger disabled:opacity-50" onclick={() => (confirming = true)}>
                <Trash2 size={12} /><span>清除检测记录</span>
              </button>
            {/if}
          </div>
        {/if}
      </div>
      <div class="grid grid-cols-2 gap-3 px-5 py-4 sm:grid-cols-4">
        {#each [
          ['本机重试时段', hasLogData ? localEvents.length : '—'],
          ['响应流重试', hasLogData ? retries : '—'],
          ['网页手动标记', webCount],
          ['网页未连通 / 总检测', `${report.failed} / ${report.total}`],
        ] as stat}
          <div class="rounded-xl bg-surface/75 px-3.5 py-3">
            <div class="text-[11.5px] text-ink-muted">{stat[0]}</div>
            <div class="mt-1 font-mono text-[19px] font-semibold tabular-nums text-ink">{stat[1]}</div>
          </div>
        {/each}
      </div>
      <p class="px-5 pb-3.5 text-[11.5px] leading-relaxed text-ink-muted">
        {#if report.logsAvailable}
          按本机 Codex 日志统计，相邻 60 秒内的流重试和 HTTP 回退合并为一段，匹配前后 30 秒的检测。开启监测后在本地留存时间和次数。网页断联需手动标记。
        {:else}
          本机 Codex 诊断日志暂时不可用，可能尚未生成或格式已变化。网页标记和网络检测仍可使用。
        {/if}
      </p>
      <div class="flex items-center gap-5 border-y border-border bg-panel-alt/60 px-5 text-[12.5px] font-medium">
        {#each ['events', 'checks'] as tab}
          <button type="button" aria-pressed={view === tab}
            onclick={() => (view = tab === 'events' ? 'events' : 'checks')}
            class="cursor-pointer border-b-2 py-2.5 {view === tab ? 'border-accent text-accent' : 'border-transparent text-ink-muted'}">
            {tab === 'events' ? '断联与重试' : '最近 60 次检测'}
          </button>
        {/each}
      </div>
      <div class="max-h-[420px] divide-y divide-border overflow-y-auto">
        {#if view === 'events'}
          {#each report.events as event}
            {@const sample = event.sample}
            <details class="group px-5 py-3.5">
              <summary class="flex cursor-pointer list-none items-center gap-3 text-[12px]">
                <div class="min-w-0 flex-1 space-y-1">
                  <div class="flex flex-wrap items-center gap-x-3 gap-y-1">
                    <span class="font-medium text-ink">{event.web ? '网页标记' : '本机 Codex'}</span>
                    <time class="font-mono text-[11.5px] tabular-nums text-ink-muted">
                      {time(event.start)}{event.end > event.start ? ` – ${time(event.end)}` : ''}
                    </time>
                  </div>
                  {#if !event.web}
                    <div class="flex items-center gap-1.5 text-ink-muted">
                      <span>重试</span><span class="font-mono">{event.retries}</span>
                      <span>·</span><span>HTTP 回退</span><span class="font-mono">{event.fallbacks}</span>
                    </div>
                  {/if}
                </div>
                <span class={sample ? tone(sample.finding) : 'text-ink-subtle'}>
                  {sample ? findings[sample.finding][0] : '缺少同期采样'}
                </span>
                <ChevronRight size={14} class="text-ink-subtle transition-transform group-open:rotate-90" />
              </summary>
              {#if sample}
                <p class="py-2.5 text-[12px] text-ink-muted"><time class="mr-3 font-mono">{time(sample.at)}</time><span>{findings[sample.finding][1]}</span></p>
                {@render evidence(sample)}
              {:else}
                <p class="pt-2 text-[12px] text-ink-muted">当时的链路状态未知。开启后台监测可记录后续重试时的网络情况。</p>
              {/if}
            </details>
          {:else}
            <p class="px-5 py-7 text-center text-[12px] text-ink-subtle">暂无重试或网页标记记录</p>
          {/each}
        {:else}
          {#each report.recent as sample}
            <details class="group px-5 py-3">
              <summary class="flex cursor-pointer list-none flex-wrap items-center gap-3 text-[12px]">
                <time class="font-mono tabular-nums text-ink-muted">{time(sample.at)}</time>
                <span class="flex-1 text-ink-muted">{triggers[sample.trigger]}</span>
                <span class={tone(sample.finding)}>{findings[sample.finding][0]}</span>
                <ChevronRight size={14} class="text-ink-subtle transition-transform group-open:rotate-90" />
              </summary>
              <p class="py-2.5 text-[12px] text-ink-muted">{findings[sample.finding][1]}</p>
              {@render evidence(sample)}
            </details>
          {:else}
            <p class="px-5 py-7 text-center text-[12px] text-ink-subtle">点击「立即检测」记录第一次采样</p>
          {/each}
        {/if}
      </div>
    </section>
  {/if}
</div>
