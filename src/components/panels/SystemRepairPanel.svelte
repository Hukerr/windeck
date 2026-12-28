<script lang="ts">
  import {
    AlertTriangle,
    CheckCircle2,
    ChevronDown,
    ChevronRight,
    ExternalLink,
    ImageOff,
    Layers,
    Loader2,
    Play,
    RefreshCw,
    Search,
    ShieldCheck,
    Wrench,
  } from 'lucide-svelte';
  import { appStore } from '../../lib/stores/app.svelte';
  import { taskStore } from '../../lib/stores/tasks.svelte';

  let confirmOp = $state<string | null>(null);
  let runningOp = $derived(taskStore.repairRunningOp);
  let lastResult = $derived(taskStore.repairLastResult);
  let showRaw = $derived(taskStore.repairShowRaw);

  let isSimple = $derived(appStore.settings.uiMode === 'simple');

  const BING_SEARCH_STORE_URL = 'ms-windows-store://pdp/?productid=9NZBF4GT040C';

  let showBingStoreFallback = $derived(
    lastResult?.op === 'taskbar_search_repair' &&
      (lastResult.exitCode !== 0 || lastResult.output.includes(BING_SEARCH_STORE_URL)),
  );

  interface RepairCard {
    op: string;
    group: 'quick' | 'system';
    title: string;
    simpleDesc: string;
    cmdHint: string;
    eta: string;
    badge: string;
    badgeCls: string;
    needsAdmin: boolean;
    confirmFirst?: boolean;
  }

  const cards: RepairCard[] = [
    {
      op: 'taskbar_search_repair',
      group: 'quick',
      title: '修复任务栏搜索 (SearchHost)',
      simpleDesc:
        '点击任务栏搜索框无响应、打不开、输入没反应或误删 BingSearch 导致搜索异常时点这个。会自动清理残留禁用策略、恢复 WSearch 服务、在当前用户会话重注册搜索组件并清理 WebView 缓存。',
      cmdHint:
        '阶段 1(提权): 删除 DisableSearchBoxSuggestions + 恢复 WSearch → 阶段 2(当前会话): 重注册 Client.CBS / StartExperiences / BingSearch + 清理 AC\\INetCache',
      eta: '约 15–30 秒',
      badge: '搜索急救',
      badgeCls: 'bg-warn/15 text-warn',
      needsAdmin: true,
      confirmFirst: true,
    },
    {
      op: 'icon_cache_rebuild',
      group: 'quick',
      title: '重建图标与缩略图缓存',
      simpleDesc: '修复空白图标或缺失的缩略图。重启资源管理器时，桌面和任务栏会短暂消失。WinDeck 会检查两者是否恢复。',
      cmdHint: '删除 IconCache.db / iconcache_*.db / thumbcache_*.db 并以标准权限重启 explorer.exe',
      eta: '约 3–20 秒 · 免管理员',
      badge: '高频急救',
      badgeCls: 'bg-ok/15 text-ok',
      needsAdmin: false,
      confirmFirst: true,
    },
    {
      op: 'dism_check',
      group: 'quick',
      title: '系统映像快速体检',
      simpleDesc: '只读检查 Windows 系统底层组件有没有损坏标记，不改动任何文件。',
      cmdHint: 'dism /Online /Cleanup-Image /CheckHealth',
      eta: '约 5 秒',
      badge: '只读',
      badgeCls: 'bg-accent-soft text-accent',
      needsAdmin: true,
    },
    {
      op: 'winsxs_analyze',
      group: 'quick',
      title: '分析 WinSxS 更新备份体积',
      simpleDesc: '看看 C:\\Windows\\WinSxS 占了多少空间，以及微软官方建不建议清理。',
      cmdHint: 'dism /Online /Cleanup-Image /AnalyzeComponentStore',
      eta: '约 20–60 秒',
      badge: '只读',
      badgeCls: 'bg-accent-soft text-accent',
      needsAdmin: true,
    },
    {
      op: 'sfc_scan',
      group: 'system',
      title: 'SFC 系统文件校验与修复',
      simpleDesc: '遇到系统报错、设置打不开、开始菜单失灵或蓝屏后，自动扫描并替换损坏的 Windows 系统文件。',
      cmdHint: 'sfc /scannow',
      eta: '约 2–6 分钟',
      badge: '经典修复',
      badgeCls: 'bg-accent-soft text-accent',
      needsAdmin: true,
    },
    {
      op: 'dism_scan',
      group: 'system',
      title: 'DISM 深度完整性扫描',
      simpleDesc: '比快速体检更彻底地逐一校验系统映像文件是否损坏（仅扫描不修改）。',
      cmdHint: 'dism /Online /Cleanup-Image /ScanHealth',
      eta: '约 2–5 分钟',
      badge: '只读',
      badgeCls: 'bg-surface text-ink-subtle ring-1 ring-border',
      needsAdmin: true,
    },
    {
      op: 'dism_restore',
      group: 'system',
      title: 'DISM 联网修复系统映像',
      simpleDesc: '如果 SFC 提示“发现损坏但无法修复”，先点这个从微软服务器拉取完好组件修复，再重跑 SFC。',
      cmdHint: 'dism /Online /Cleanup-Image /RestoreHealth',
      eta: '约 3–10 分钟（需联网）',
      badge: '深度修复',
      badgeCls: 'bg-warn/15 text-warn',
      needsAdmin: true,
      confirmFirst: true,
    },
    {
      op: 'winsxs_cleanup',
      group: 'system',
      title: '清理 WinSxS 旧版更新组件',
      simpleDesc: '安全清理已被新补丁取代的旧版 Windows 更新备份，通常可帮 C 盘释放 1–5 GB 空间。',
      cmdHint: 'dism /Online /Cleanup-Image /StartComponentCleanup',
      eta: '约 2–8 分钟',
      badge: '释放 C 盘',
      badgeCls: 'bg-ok/15 text-ok',
      needsAdmin: true,
      confirmFirst: true,
    },
    {
      op: 'wu_reset',
      group: 'system',
      title: '重置 Windows 更新组件缓存',
      simpleDesc: 'Windows 更新一直卡在 0%/100% 或反复报错时使用：校验停止更新服务后清空下载队列并安全备份重建签名库。',
      cmdHint: '校验停止 UsoSvc/bits/wuauserv/cryptsvc → 清空 Download & 重命名 catroot2.bak → 校验重启服务',
      eta: '约 15–30 秒',
      badge: '高阶急救',
      badgeCls: 'bg-danger/15 text-danger',
      needsAdmin: true,
      confirmFirst: true,
    },
  ];

  async function runRepair(card: RepairCard) {
    if (!appStore.inTauri || taskStore.repairRunningOp) return;
    if (card.confirmFirst && confirmOp !== card.op) {
      confirmOp = card.op;
      return;
    }
    confirmOp = null;
    await taskStore.runSystemRepair(card.op, card.title, card.eta, isSimple);
  }
</script>

<div class="space-y-4" data-qs-busy={confirmOp ? true : undefined}>
  <section class="rounded-xl border border-border bg-panel p-5">
    <div class="flex items-start gap-3">
      <Wrench class="mt-0.5 h-5 w-5 shrink-0 text-accent" />
      <div class="space-y-1">
        <h3 class="text-[15px] font-semibold text-ink">
          {isSimple ? 'Windows 系统急救与健康修复' : '系统健康与组件修复 · SearchHost / DISM / SFC / WinSxS'}
        </h3>
        <p class="text-[12.5px] text-ink-subtle">
          {#if isSimple}
            全部调用微软官方自带修复命令，不装第三方驱动、不改个人文件。任务栏搜索失灵可直接点「修复任务栏搜索」；系统卡顿报错推荐顺序：「快速体检」→「SFC 校验修复」→「DISM 联网修复」。
          {:else}
            受控白名单执行任务栏搜索两阶段修复、`dism.exe`、`sfc.exe`（自动解码 UTF-16LE 输出）、标准权限图标库重建与安全校验版 WU 缓存重置，每次执行均记入 SQLite 审计日志。
          {/if}
        </p>
      </div>
    </div>
  </section>

  {#if lastResult}
    {@const isOk = lastResult.exitCode === 0 || lastResult.exitCode === 3010}
    <section class="rounded-xl border {isOk ? 'border-ok/40 bg-ok/5' : 'border-danger/45 bg-danger/5'} p-4">
      <div class="flex flex-wrap items-start justify-between gap-2">
        <div class="flex items-start gap-2.5">
          {#if isOk}
            <CheckCircle2 class="mt-0.5 h-4.5 w-4.5 shrink-0 text-ok" />
          {:else}
            <AlertTriangle class="mt-0.5 h-4.5 w-4.5 shrink-0 text-danger" />
          {/if}
          <div>
            <div class="flex flex-wrap items-center gap-1.5 text-[13.5px] font-semibold text-ink">
              <span>{lastResult.label}</span>
              {#if !isOk}
                <span class="rounded-full bg-danger/15 px-2 py-0.5 text-[10.5px] font-medium text-danger">
                  未完全成功 · 返回码 {lastResult.exitCode}
                </span>
              {/if}
              <span class="font-mono text-[11px] font-normal text-ink-subtle">
                耗时 {lastResult.elapsedSecs}s · 返回码 {lastResult.exitCode}
              </span>
            </div>
            <p class="mt-0.5 text-[12.5px] text-ink">{lastResult.summary}</p>
            {#if lastResult.rebootRecommended}
              <p class="mt-1 text-[11.5px] font-medium text-warn">
                建议稍后重启电脑，让修复后的系统组件完全生效。
              </p>
            {/if}
            {#if showBingStoreFallback}
              <div class="mt-2">
                <a
                  href={BING_SEARCH_STORE_URL}
                  class="inline-flex items-center gap-1.5 rounded-lg bg-accent px-3 py-1.5 text-[12px] font-medium text-accent-ink hover:brightness-110"
                >
                  <ExternalLink class="h-3.5 w-3.5" />
                  <span>打开 Microsoft Store 装回 Microsoft Bing Search</span>
                </a>
              </div>
            {/if}
          </div>
        </div>
        {#if lastResult.output}
          <button
            type="button"
            onclick={() => (taskStore.repairShowRaw = !taskStore.repairShowRaw)}
            class="inline-flex items-center gap-1 rounded-md border border-border bg-panel px-2.5 py-1 text-[11.5px] text-ink-subtle hover:text-ink cursor-pointer"
          >
            {#if showRaw}<ChevronDown class="h-3.5 w-3.5" />{:else}<ChevronRight class="h-3.5 w-3.5" />{/if}
            <span>{showRaw ? '收起原始输出' : '展开原始输出'}</span>
          </button>
        {/if}
      </div>
      {#if showRaw && lastResult.output}
        <pre class="mt-3 max-h-64 overflow-auto rounded-lg border border-border bg-surface p-3 font-mono text-[11px] leading-relaxed whitespace-pre-wrap text-ink">{lastResult.output}</pre>
      {/if}
    </section>
  {/if}

  <div class="grid gap-3 md:grid-cols-2">
    {#each cards as card (card.op)}
      <div class="flex flex-col justify-between gap-3 rounded-xl border border-border bg-panel p-4">
        <div class="space-y-1.5">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex items-center gap-2">
              {#if card.op === 'taskbar_search_repair'}
                <Search class="h-4 w-4 text-warn" />
              {:else if card.op === 'icon_cache_rebuild'}
                <ImageOff class="h-4 w-4 text-ok" />
              {:else if card.op.startsWith('winsxs')}
                <Layers class="h-4 w-4 text-accent" />
              {:else if card.op === 'wu_reset'}
                <RefreshCw class="h-4 w-4 text-danger" />
              {:else}
                <ShieldCheck class="h-4 w-4 text-accent" />
              {/if}
              <h4 class="text-[13.5px] font-semibold text-ink">{card.title}</h4>
            </div>
            <span class="rounded-full px-2 py-0.5 text-[10.5px] font-medium {card.badgeCls}">
              {card.badge}
            </span>
          </div>
          <p class="text-[12px] leading-relaxed text-ink-subtle">{card.simpleDesc}</p>
          {#if !isSimple}
            <div class="rounded-md bg-surface px-2.5 py-1 font-mono text-[10.5px] text-ink-subtle">
              {card.cmdHint}
            </div>
          {/if}
        </div>

        <div class="flex items-center justify-between gap-2 border-t border-border/70 pt-2.5">
          <span class="text-[11px] text-ink-subtle">
            {card.eta}{#if card.needsAdmin} · 需管理员{/if}
          </span>
          <div class="flex items-center gap-1.5">
            {#if confirmOp === card.op}
              <button
                type="button"
                onclick={() => (confirmOp = null)}
                class="rounded-md border border-border px-2.5 py-1 text-[11.5px] text-ink-subtle hover:text-ink cursor-pointer"
              >
                取消
              </button>
              <button
                type="button"
                onclick={() => runRepair(card)}
                class="inline-flex items-center gap-1 rounded-md bg-warn px-3 py-1 text-[11.5px] font-medium text-white hover:brightness-110 cursor-pointer"
              >
                确认执行
              </button>
            {:else}
              <button
                type="button"
                onclick={() => runRepair(card)}
                disabled={!!runningOp || !appStore.inTauri}
                class="inline-flex items-center gap-1.5 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12px] font-medium text-ink transition hover:border-accent/60 hover:text-accent disabled:opacity-50 cursor-pointer"
              >
                {#if runningOp === card.op}
                  <Loader2 class="h-3.5 w-3.5 animate-spin" />
                  <span>执行中…</span>
                {:else}
                  <Play class="h-3.5 w-3.5" />
                  <span>立即运行</span>
                {/if}
              </button>
            {/if}
          </div>
        </div>
      </div>
    {/each}
  </div>
</div>
