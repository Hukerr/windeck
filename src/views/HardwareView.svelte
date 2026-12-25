<script lang="ts">
  import { onMount } from 'svelte';
  import {
    ArrowUpLeft,
    CheckCircle2,
    Cpu,
    FolderOpen,
    FolderSearch,
    HardDrive,
    Loader2,
    MemoryStick,
    RefreshCw,
    Sparkles,
    Star,
    Thermometer,
    Trash2,
    Zap,
  } from 'lucide-svelte';
  import ModeToggle from '../components/ModeToggle.svelte';
  import CpuGuardPanel from '../components/panels/CpuGuardPanel.svelte';
  import HardwareSpecsPanel from '../components/panels/HardwareSpecsPanel.svelte';
  import MemoryMonitorPanel from '../components/panels/MemoryMonitorPanel.svelte';
  import { api, formatApiError } from '../lib/api';
  import { formatBytes } from '../lib/format';
  import { appStore } from '../lib/stores/app.svelte';
  import { taskStore } from '../lib/stores/tasks.svelte';
  import type {
    AppCacheItem,
    DiskHealthSnapshot,
  } from '../lib/types';

  type TabId = 'specs' | 'smart' | 'space' | 'caches' | 'memory' | 'cpu';
  let tab = $state<TabId>('smart');
  let isSimple = $derived(appStore.settings.uiMode === 'simple');

  // SMART
  let diskSnap = $state<DiskHealthSnapshot | null>(null);
  let diskLoading = $state(false);
  let trimBusy = $state<string | null>(null);
  let smartElevBusy = $state(false);

  // Space Analyzer (backed by taskStore so route/tab switches never lose in-flight scan)
  let scanRoot = $derived(taskStore.spaceScanRoot);
  let spaceRes = $derived(taskStore.spaceRes);
  let spaceLoading = $derived(taskStore.spaceLoading);
  let spaceView = $derived(taskStore.spaceView);

  // App Caches
  let caches = $state<AppCacheItem[]>([]);
  let cacheLoading = $state(false);
  let cacheChecked = $state<Record<string, boolean>>({});
  let cleaning = $derived(taskStore.cacheCleaning);

  let scanned = $state(false);
  let cacheReview = $state<HTMLDialogElement>();
  let selectedCaches = $derived(caches.filter(c => c.canClean && cacheChecked[c.id]));
  let selectedCacheBytes = $derived(selectedCaches.reduce((sum, c) => sum + c.sizeBytes, 0));

  function syncRequestedTab() {
    const req = appStore.consumeTabFor('hardware');
    if (
      req === 'specs' ||
      req === 'smart' ||
      req === 'space' ||
      req === 'caches' ||
      req === 'memory' ||
      req === 'cpu'
    ) {
      tab = req;
    }
  }

  $effect(() => {
    void appStore.tabRequestNonce;
    syncRequestedTab();
  });

  $effect(() => {
    if (!appStore.inTauri) return;
    if (tab === 'smart' && !diskSnap && !diskLoading) void loadDiskHealth();
    if (tab === 'caches' && !scanned && !cacheLoading) void loadCaches();
  });

  onMount(() => {
    syncRequestedTab();
    if (appStore.inTauri && tab === 'smart') void loadDiskHealth();
  });

  async function loadDiskHealth() {
    diskLoading = true;
    try {
      diskSnap = await api.getDiskHealth();
    } catch (err) {
      appStore.pushToast('error', `读取硬盘健康状态失败：${formatApiError(err)}`);
    } finally {
      diskLoading = false;
    }
  }

  async function restartAdminForSmart() {
    if (!appStore.inTauri || smartElevBusy) return;
    smartElevBusy = true;
    try {
      const msg = await api.restartAsAdmin('hardware:smart');
      appStore.pushToast('ok', msg);
    } catch (err) {
      smartElevBusy = false;
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  async function runTrim(driveLetter: string) {
    trimBusy = driveLetter;
    appStore.busyLabel = `正在对 ${driveLetter}: 盘执行优化 / SSD TRIM…`;
    try {
      const res = await api.executeAction('hardware.disk.trim', { driveLetter });
      appStore.pushToast('ok', res.message);
      await Promise.all([appStore.refreshElevation(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      trimBusy = null;
      appStore.busyLabel = null;
    }
  }

  async function pickFolderForSpace() {
    try {
      const picked = await api.pickPathDialog({
        pickFolder: true,
        title: '选择要分析空间占用的文件夹',
      });
      if (picked) {
        taskStore.spaceScanRoot = picked;
        await runSpaceScan(picked);
      }
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    }
  }

  async function runSpaceScan(target = taskStore.spaceScanRoot) {
    await taskStore.runDiskSpaceScan(target);
  }

  function goParentDir() {
    const clean = scanRoot.replace(/[\\/]+$/, '');
    const idx = clean.lastIndexOf('\\');
    if (idx <= 2) {
      if (clean.length >= 2 && clean[1] === ':') {
        void runSpaceScan(`${clean.slice(0, 2)}\\`);
      }
      return;
    }
    void runSpaceScan(clean.slice(0, idx));
  }

  async function loadCaches() {
    if (cacheLoading) return;
    cacheLoading = true;
    scanned = true;
    cacheChecked = {};
    try {
      caches = await api.scanAppCaches(true);
    } catch (err) {
      appStore.pushToast('error', `扫描缓存失败：${formatApiError(err)}`);
      caches = [];
    } finally {
      cacheLoading = false;
    }
  }

  function selectSafeCaches() {
    const next: Record<string, boolean> = {};
    for (const c of caches) {
      if (c.canClean && c.safeDefault && c.id !== 'recycle_bin') next[c.id] = true;
    }
    cacheChecked = next;
  }

  async function cleanSelectedCaches() {
    if (!cacheReview?.open || !selectedCaches.length || cleaning || cacheLoading) return;
    const ids = selectedCaches.map(c => c.id);
    cacheReview.close();
    await taskStore.cleanSelectedCaches(ids, loadCaches);
  }

  const cacheCategoryBadge = (cat: string): { label: string; cls: string } | null => {
    switch (cat) {
      case 'ai':
        return { label: 'AI 工具', cls: 'bg-accent-soft text-accent' };
      case 'social':
        return { label: '国产软件', cls: 'bg-accent-soft text-accent' };
      case 'game':
        return { label: '显卡/游戏', cls: 'bg-surface text-ink-subtle ring-1 ring-border' };
      case 'dev':
        return { label: '开发', cls: 'bg-surface text-ink-subtle ring-1 ring-border' };
      case 'readonly_app':
        return { label: '只读防误删', cls: 'bg-warn/15 text-warn' };
      default:
        return null;
    }
  };

  const tabMeta: { id: TabId; label: string; simpleLabel: string; desc: string }[] = [
    {
      id: 'specs',
      label: '完整硬件配置单',
      simpleLabel: '硬件配置单',
      desc: '汇总 CPU、主板 BIOS、每根内存条、显卡、显示器、硬盘与网卡，支持一键复制导出',
    },
    {
      id: 'smart',
      label: '磁盘 SMART 与 TRIM',
      simpleLabel: '硬盘健康与保养',
      desc: '查看固态硬盘温度、剩余寿命、通电小时，并按需执行 SSD TRIM 保持读写高速',
    },
    {
      id: 'space',
      label: '空间占用与大文件分析',
      simpleLabel: '查谁占了硬盘',
      desc: '快速找出最占空间的文件夹和 Top 40 超大文件，支持逐级下钻与定位',
    },
    {
      id: 'caches',
      label: '应用、国产与 AI 缓存清理',
      simpleLabel: '清理垃圾缓存',
      desc: '清理浏览器/IDE/Steam/NVIDIA/Cursor 等安全缓存；微信/QQ/Ollama/WSL 仅只读统计防误删',
    },
    {
      id: 'memory',
      label: '内存监控与自动释放',
      simpleLabel: '内存监控与释放',
      desc: '提交内存预警、进程增长排行、历史快照与物理内存释放',
    },
    {
      id: 'cpu',
      label: 'CPU 防卡顿与诊断',
      simpleLabel: 'CPU 防卡顿',
      desc: '高负载自动降权留核（ProBalance）、按进程名分组抓取卡顿真凶、压缩内存透视与 Cargo 核数限制',
    },
  ];
</script>

<div class="mx-auto {isSimple ? 'max-w-5xl space-y-4' : 'max-w-6xl space-y-5'}">
  {#if !appStore.isFocusedDetail}
  <div class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-panel p-4">
    <div>
      <h2 class="text-[16px] font-semibold text-ink">
        {isSimple ? '硬盘健康、空间清理与内存释放' : '磁盘、内存与空间分析'}
      </h2>
      <p class="mt-0.5 text-[12.5px] text-ink-subtle">
        {tabMeta.find((t) => t.id === tab)?.desc}
      </p>
    </div>
    <div class="flex items-center gap-2">
      <button
        type="button"
        onclick={() => {
          const m = tabMeta.find((t) => t.id === tab)!;
          void appStore.toggleFavorite({
            route: 'hardware',
            tab: m.id,
            label: m.simpleLabel,
            desc: m.desc,
          });
        }}
        class="flex items-center gap-1 rounded-lg border border-border bg-surface px-2.5 py-1.5 text-[12px] text-ink-muted hover:text-ink cursor-pointer"
      >
        <Star
          size={13}
          class={appStore.isFavorite('hardware', tab) ? 'text-warn' : ''}
          fill={appStore.isFavorite('hardware', tab) ? 'currentColor' : 'none'}
        />
        <span>{appStore.isFavorite('hardware', tab) ? '已收藏' : '收藏'}</span>
      </button>
      <ModeToggle />
    </div>
  </div>

  <!-- Sub-tabs -->
  <div class="flex flex-wrap items-center gap-1.5 rounded-xl border border-border bg-panel p-1.5">
    {#each tabMeta as item}
      <button
        type="button"
        onclick={() => (tab = item.id)}
        class="flex items-center gap-2 rounded-lg px-3.5 py-2 text-[13px] font-medium transition-colors cursor-pointer {tab === item.id
          ? 'bg-accent text-white shadow-xs'
          : 'text-ink-muted hover:bg-surface hover:text-ink'}"
      >
        {#if item.id === 'specs'}
          <Cpu size={14} />
        {:else if item.id === 'smart'}
          <HardDrive size={14} />
        {:else if item.id === 'space'}
          <FolderSearch size={14} />
        {:else if item.id === 'caches'}
          <Sparkles size={14} />
        {:else if item.id === 'memory'}
          <MemoryStick size={14} />
        {:else}
          <Zap size={14} />
        {/if}
        <span>{isSimple ? item.simpleLabel : item.label}</span>
      </button>
    {/each}
  </div>
  {/if}

  {#if tab === 'specs'}
    <HardwareSpecsPanel />

  <!-- TAB 1: Disk SMART & TRIM -->
  {:else if tab === 'smart'}
    <div class="space-y-4">
      <div class="flex items-center justify-between">
        <h3 class="text-[13.5px] font-semibold text-ink">物理硬盘健康度（SMART）</h3>
        <button
          type="button"
          onclick={loadDiskHealth}
          disabled={diskLoading}
          class="flex items-center gap-1.5 rounded-lg border border-border bg-panel px-3 py-1.5 text-[12px] text-ink-muted hover:text-ink cursor-pointer"
        >
          <RefreshCw size={13} class={diskLoading ? 'animate-spin' : ''} />
          <span>刷新读取</span>
        </button>
      </div>

      {#if diskLoading && !diskSnap}
        <div class="rounded-xl border border-border bg-panel py-10 text-center text-[13px] text-ink-subtle">
          正在读取硬盘 SMART 传感器数据…
        </div>
      {:else if diskSnap}
        <div class="grid gap-3 md:grid-cols-2">
          {#each diskSnap.physicalDisks as d (`${d.friendlyName}-${d.serialRaw}`)}
            <div class="rounded-xl border border-border bg-panel p-4 space-y-3">
              <div class="flex items-start justify-between gap-2">
                <div class="min-w-0">
                  <div class="truncate text-[14px] font-semibold text-ink">{d.friendlyName}</div>
                  <p class="mt-0.5 text-[12px] text-ink-subtle">{d.friendlyDesc}</p>
                </div>
                <span
                  class="shrink-0 rounded-full px-2.5 py-0.5 text-[11px] font-medium {d.healthStatus === 'Healthy'
                    ? 'bg-ok/15 text-ok'
                    : d.healthStatus === 'Warning'
                      ? 'bg-warn/15 text-warn'
                      : 'bg-danger/15 text-danger'}"
                >
                  {d.healthLabel}
                </span>
              </div>

              <div class="grid grid-cols-3 gap-2 text-center">
                <div class="rounded-lg border border-border bg-surface/60 p-2.5">
                  <div class="flex items-center justify-center gap-1 text-[11px] text-ink-subtle">
                    <Thermometer size={12} /> 温度
                  </div>
                  <div
                    class="mt-0.5 text-[15px] font-semibold font-mono {d.temperatureC === null
                      ? 'text-ink-subtle'
                      : d.temperatureC >= 65
                        ? 'text-danger'
                        : d.temperatureC >= 55
                          ? 'text-warn'
                          : 'text-ink'}"
                  >
                    {d.temperatureC !== null ? `${d.temperatureC}°C` : '—'}
                  </div>
                </div>
                <div class="rounded-lg border border-border bg-surface/60 p-2.5">
                  <div class="text-[11px] text-ink-subtle">剩余寿命</div>
                  <div
                    class="mt-0.5 text-[15px] font-semibold font-mono {d.remainingLifePercent === null
                      ? 'text-ink-subtle'
                      : d.remainingLifePercent <= 15
                        ? 'text-danger'
                        : d.remainingLifePercent <= 40
                          ? 'text-warn'
                          : 'text-ok'}"
                  >
                    {d.remainingLifePercent !== null ? `${d.remainingLifePercent}%` : '—'}
                  </div>
                  {#if d.wearPercent !== null}
                    <div class="text-[10px] font-mono text-ink-subtle">已用损耗 {d.wearPercent}%</div>
                  {/if}
                </div>
                <div class="rounded-lg border border-border bg-surface/60 p-2.5">
                  <div class="text-[11px] text-ink-subtle">通电时长</div>
                  <div
                    class="mt-0.5 text-[15px] font-semibold font-mono {d.powerOnHours === null
                      ? 'text-ink-subtle'
                      : 'text-ink'}"
                  >
                    {d.powerOnHours !== null ? `${d.powerOnHours.toLocaleString()}h` : '—'}
                  </div>
                  {#if d.powerOnHours !== null && d.powerOnHours >= 24}
                    <div class="text-[10px] font-mono text-ink-subtle">
                      约 {Math.round(d.powerOnHours / 24).toLocaleString()} 天
                    </div>
                  {/if}
                </div>
              </div>

              {#if d.temperatureC === null && d.remainingLifePercent === null && d.powerOnHours === null}
                <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-surface/40 px-3 py-2 text-[11.5px] text-ink-subtle">
                  <span>
                    {appStore.elevation.isSelfElevated
                      ? '该硬盘或当前存储控制器未暴露 SMART 详细传感器（常见于部分 USB / RAID 阵列）。'
                      : '当前为普通权限，部分 SATA / USB / RAID 硬盘的 SMART 传感器需以管理员身份读取。'}
                  </span>
                  {#if !appStore.elevation.isSelfElevated}
                    <button
                      type="button"
                      onclick={() => void restartAdminForSmart()}
                      disabled={smartElevBusy}
                      class="shrink-0 rounded-md border border-border bg-panel px-2 py-1 text-[11px] text-ink hover:border-accent hover:text-accent disabled:opacity-50 cursor-pointer"
                    >
                      {smartElevBusy ? '重启中…' : '以管理员身份重启'}
                    </button>
                  {/if}
                </div>
              {/if}

              {#if !isSimple}
                <div class="flex flex-wrap gap-x-4 gap-y-1 text-[11px] font-mono text-ink-subtle border-t border-border pt-2">
                  <span>容量：{formatBytes(d.sizeBytes)}</span>
                  <span>总线：{d.busType} / {d.mediaType}</span>
                  {#if d.firmwareVersion}<span>固件：{d.firmwareVersion}</span>{/if}
                  {#if d.serialRaw}<span>SN：{d.serialRaw}</span>{/if}
                  {#if d.dataReadBytes != null}<span>累计读：{formatBytes(d.dataReadBytes)}</span>{/if}
                  {#if d.dataWrittenBytes != null}<span>累计写：{formatBytes(d.dataWrittenBytes)}</span>{/if}
                  {#if d.availableSparePercent != null}<span>备用空间：{d.availableSparePercent}%</span>{/if}
                  {#if d.powerCycles != null}<span>通电次数：{d.powerCycles.toLocaleString()}</span>{/if}
                  {#if d.unsafeShutdowns != null}<span>异常断电：{d.unsafeShutdowns.toLocaleString()}</span>{/if}
                  {#if d.mediaErrors != null}<span>介质错误：{d.mediaErrors}</span>{/if}
                  {#if d.readErrors !== null}<span>读错：{d.readErrors}</span>{/if}
                  {#if d.writeErrors !== null}<span>写错：{d.writeErrors}</span>{/if}
                </div>
              {/if}
            </div>
          {/each}
        </div>

        <!-- Volumes & TRIM -->
        <div class="rounded-xl border border-border bg-panel p-4 space-y-3">
          <div>
            <h3 class="text-[14px] font-semibold text-ink">分区容量与一键 SSD TRIM 优化</h3>
            <p class="text-[12px] text-ink-subtle">
              固态硬盘定期 TRIM 可保持写入不掉速；机械硬盘会自动改为碎片整理。也可点“分析空间”直接查大文件。
            </p>
          </div>
          <div class="grid gap-3 md:grid-cols-2">
            {#each diskSnap.volumes as v (v.driveLetter)}
              <div class="rounded-lg border border-border bg-surface/50 p-3 space-y-2">
                <div class="flex items-center justify-between gap-2">
                  <div class="text-[13px] font-semibold text-ink">
                    {v.label} ({v.driveLetter}:)
                    {#if !isSimple}
                      <span class="ml-1 font-mono text-[11px] font-normal text-ink-subtle">{v.fileSystem}</span>
                    {/if}
                  </div>
                  <span class="text-[11.5px] font-mono text-ink-muted">
                    剩 {formatBytes(v.freeBytes)} / {formatBytes(v.totalBytes)}
                  </span>
                </div>
                <div class="h-2 overflow-hidden rounded-full bg-border">
                  <div
                    class="h-full rounded-full transition-all {v.usedPercent >= 90
                      ? 'bg-danger'
                      : v.usedPercent >= 75
                        ? 'bg-warn'
                        : 'bg-accent'}"
                    style="width: {Math.min(100, v.usedPercent)}%"
                  ></div>
                </div>
                <div class="flex items-center justify-between pt-1">
                  <span class="text-[11px] text-ink-subtle">已用 {v.usedPercent}%</span>
                  <div class="flex items-center gap-1.5">
                    <button
                      type="button"
                      onclick={() => {
                        tab = 'space';
                        void runSpaceScan(`${v.driveLetter}:\\`);
                      }}
                      class="rounded-md border border-border bg-panel px-2.5 py-1 text-[11.5px] text-ink-muted hover:text-ink cursor-pointer"
                    >
                      分析空间
                    </button>
                    <button
                      type="button"
                      onclick={() => void runTrim(v.driveLetter)}
                      disabled={trimBusy !== null}
                      class="flex items-center gap-1 rounded-md bg-accent-soft px-2.5 py-1 text-[11.5px] font-medium text-accent hover:bg-accent hover:text-white disabled:opacity-50 cursor-pointer"
                    >
                      <Zap size={12} />
                      <span>{trimBusy === v.driveLetter ? '优化中…' : '立即 TRIM'}</span>
                    </button>
                  </div>
                </div>
              </div>
            {/each}
          </div>
        </div>
      {/if}
    </div>

  <!-- TAB 2: Space Usage & Large Files -->
  {:else if tab === 'space'}
    <div class="rounded-xl border border-border bg-panel p-4 space-y-4">
      <div class="flex flex-wrap items-center gap-2">
        <input
          bind:value={taskStore.spaceScanRoot}
          onkeydown={(e) => e.key === 'Enter' && void runSpaceScan()}
          type="text"
          placeholder="输入盘符或文件夹路径，例如 C:\ 或 C:\Users"
          class="min-w-[240px] flex-1 rounded-lg border border-border bg-surface px-3 py-1.5 text-[13px] font-mono text-ink outline-none focus:border-accent"
        />
        <button
          type="button"
          onclick={pickFolderForSpace}
          class="flex items-center gap-1.5 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12.5px] text-ink hover:border-border-strong cursor-pointer"
        >
          <FolderOpen size={14} />
          <span>选择文件夹</span>
        </button>
        <button
          type="button"
          onclick={() => void runSpaceScan()}
          disabled={spaceLoading}
          class="flex items-center gap-1.5 rounded-lg bg-accent px-4 py-1.5 text-[12.5px] font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
        >
          {#if spaceLoading}
            <Loader2 size={14} class="animate-spin" />
          {:else}
            <FolderSearch size={14} />
          {/if}
          <span>{spaceLoading ? '扫描中…' : '开始分析'}</span>
        </button>
      </div>

      <div class="flex flex-wrap items-center gap-1.5 text-[11.5px]">
        <span class="text-ink-subtle">常用快捷扫描：</span>
        {#each ['C:\\', 'C:\\Users', 'C:\\Program Files', 'C:\\ProgramData'] as quick}
          <button
            type="button"
            onclick={() => void runSpaceScan(quick)}
            disabled={spaceLoading}
            class="rounded-md border border-border bg-surface px-2 py-0.5 font-mono text-ink-muted hover:border-accent hover:text-accent cursor-pointer"
          >
            {quick}
          </button>
        {/each}
      </div>

      {#if spaceRes}
        <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-surface/60 px-3.5 py-2 text-[12px]">
          <div class="flex flex-wrap items-center gap-3">
            <button
              type="button"
              onclick={goParentDir}
              class="flex items-center gap-1 rounded border border-border bg-panel px-2 py-0.5 text-ink-muted hover:text-ink cursor-pointer"
            >
              <ArrowUpLeft size={12} /> 上一级
            </button>
            <span>已统计：<strong class="text-ink">{formatBytes(spaceRes.totalScannedBytes)}</strong>（{spaceRes.totalFiles.toLocaleString()} 个文件，耗时 {(spaceRes.elapsedMs / 1000).toFixed(2)}s）</span>
            {#if spaceRes.truncated}
              <span class="rounded-full bg-warn/15 px-2 py-0.5 text-[11px] text-warn">
                已达安全上限（8s/25万项），点进具体子目录可获得精确体积
              </span>
            {/if}
          </div>
          <div class="flex items-center gap-1 rounded-md border border-border bg-panel p-0.5">
            <button
              type="button"
              onclick={() => (taskStore.spaceView = 'dirs')}
              class="rounded px-2 py-0.5 text-[11.5px] cursor-pointer {spaceView === 'dirs'
                ? 'bg-accent text-white'
                : 'text-ink-muted'}"
            >
              文件夹排行 ({spaceRes.directories.length})
            </button>
            <button
              type="button"
              onclick={() => (taskStore.spaceView = 'files')}
              class="rounded px-2 py-0.5 text-[11.5px] cursor-pointer {spaceView === 'files'
                ? 'bg-accent text-white'
                : 'text-ink-muted'}"
            >
              超大文件 Top {spaceRes.largestFiles.length}
            </button>
          </div>
        </div>

        <div class="max-h-[440px] overflow-y-auto divide-y divide-border rounded-lg border border-border">
          {#each spaceView === 'dirs' ? spaceRes.directories : spaceRes.largestFiles as entry (entry.path + entry.name)}
            <div class="flex items-center justify-between gap-3 px-3.5 py-2.5 hover:bg-surface/60">
              <div class="min-w-0 flex-1 space-y-1">
                <div class="flex items-center justify-between gap-2 text-[12.5px]">
                  <span class="truncate font-medium text-ink">
                    {entry.isDir ? '📁 ' : '📄 '}{entry.name}
                  </span>
                  <span class="shrink-0 font-mono text-ink-muted">
                    {formatBytes(entry.sizeBytes)}
                    <span class="ml-1 text-[11px] text-ink-subtle">({entry.percentOfParent.toFixed(1)}%)</span>
                  </span>
                </div>
                <div class="h-1.5 overflow-hidden rounded-full bg-border">
                  <div
                    class="h-full rounded-full bg-accent/80"
                    style="width: {Math.max(1, Math.min(100, entry.percentOfParent))}%"
                  ></div>
                </div>
                {#if !isSimple || !entry.isDir}
                  <div class="truncate font-mono text-[11px] text-ink-subtle">{entry.path}</div>
                {/if}
              </div>
              <div class="flex shrink-0 items-center gap-1.5">
                {#if entry.isDir}
                  <button
                    type="button"
                    onclick={() => void runSpaceScan(entry.path)}
                    class="rounded-md border border-accent/40 bg-accent-soft px-2 py-1 text-[11.5px] text-accent hover:bg-accent hover:text-white cursor-pointer"
                  >
                    进入
                  </button>
                {/if}
                <button
                  type="button"
                  onclick={() => void api.revealInExplorer(entry.path)}
                  class="rounded-md border border-border bg-surface px-2 py-1 text-[11.5px] text-ink-muted hover:text-ink cursor-pointer"
                  title="在资源管理器中定位"
                >
                  定位
                </button>
              </div>
            </div>
          {/each}
        </div>
      {:else if !spaceLoading}
        <div class="rounded-lg border border-dashed border-border py-12 text-center text-[13px] text-ink-subtle">
          点击「开始分析」或上方快捷目录，快速找出最占空间的文件夹与大文件（自动跳过符号链接与 NTFS 联接点，单次最长 8 秒不卡死）。
        </div>
      {/if}
    </div>

  <!-- TAB 3: App Cache Cleaner -->
  {:else if tab === 'caches'}
    <div class="rounded-xl border border-border bg-panel p-4 space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h3 class="text-[14px] font-semibold text-ink">应用与系统缓存扫描</h3>
          <p class="text-[12px] text-ink-subtle">
            已勾选 <strong>{selectedCaches.length}</strong> 项，预计释放
            <strong class="text-accent">{formatBytes(selectedCacheBytes)}</strong>（正在被占用的文件会自动跳过）。
          </p>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <button
            type="button"
            disabled={cacheLoading || cleaning}
            onclick={selectSafeCaches}
            class="rounded-lg border border-border bg-surface px-2.5 py-1.5 text-[12px] text-ink-muted hover:text-ink cursor-pointer"
          >
            勾选推荐安全项
          </button>
          <button
            type="button"
            onclick={loadCaches}
            disabled={cacheLoading || cleaning}
            class="flex items-center gap-1 rounded-lg border border-border bg-surface px-2.5 py-1.5 text-[12px] text-ink-muted hover:text-ink cursor-pointer"
          >
            <RefreshCw size={13} class={cacheLoading ? 'animate-spin' : ''} />
            <span>重新扫描</span>
          </button>
          <button
            type="button"
            onclick={() => cacheReview?.showModal()}
            disabled={cleaning || cacheLoading || selectedCaches.length === 0}
            class="flex items-center gap-1.5 rounded-lg bg-accent px-3.5 py-1.5 text-[12.5px] font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
          >
            <Trash2 size={13.5} />
            <span>{cleaning ? '清理中…' : '查看清理清单'}</span>
          </button>
        </div>
      </div>

      <dialog bind:this={cacheReview} aria-labelledby="cache-review-heading"
        class="m-auto w-[min(540px,90vw)] rounded-2xl border border-border bg-panel p-6 text-ink shadow-xl backdrop:bg-black/50 backdrop:backdrop-blur-sm"
        style="background: var(--bg-solid)">
        <h3 id="cache-review-heading" class="text-lg font-semibold">确认清理范围</h3>
        <p class="mt-2 text-[13px] text-ink-muted">预计释放 <strong>{formatBytes(selectedCacheBytes)}</strong>。已占用的文件会跳过，删除后无法撤销。</p>
        <ul class="my-4 max-h-[40vh] divide-y divide-border overflow-y-auto">
          {#each selectedCaches as c (c.id)}
            <li class="space-y-1 py-3 text-[13px]">
              <div class="flex justify-between gap-3 font-medium">
                <span>{c.label}</span><span class="shrink-0 tabular-nums">{formatBytes(c.sizeBytes)}</span>
              </div>
              {#if c.id === 'recycle_bin'}
                <p class="text-danger">将永久删除回收站中的全部内容。</p>
              {:else}
                <p class="break-all text-xs text-ink-muted">{c.path}</p>
              {/if}
              {#if c.needsElevation}<span class="text-xs text-warn">需管理员</span>{/if}
            </li>
          {/each}
        </ul>
        <div class="flex justify-end gap-2">
          <button type="button" class="cursor-pointer rounded-xl bg-surface px-4 py-2" onclick={() => cacheReview?.close()}>取消</button>
          <button type="button" class="cursor-pointer rounded-xl bg-danger px-4 py-2 font-medium text-white disabled:opacity-50"
            disabled={cleaning || cacheLoading || !selectedCaches.length} onclick={cleanSelectedCaches}>确认清理</button>
        </div>
      </dialog>
      {#if cacheLoading && caches.length === 0}
        <div class="py-10 text-center text-[13px] text-ink-subtle">正在计算各应用与系统缓存体积…</div>
      {:else if !caches.length}
        <p class="py-6 text-center text-[13px] text-ink-muted">暂无扫描结果，可重新扫描。</p>
      {:else}
        <div class="divide-y divide-border overflow-hidden rounded-lg border border-border">
          {#each caches as c (c.id)}
            <div class="flex flex-wrap items-center justify-between gap-3 px-3.5 py-3 {c.canClean ? 'hover:bg-surface/60' : 'bg-surface/30 opacity-85'}">
              <label class="flex min-w-0 flex-1 items-start gap-3 {c.canClean ? 'cursor-pointer' : ''}">
                {#if c.canClean}
                  <input
                    type="checkbox"
                    disabled={cacheLoading || cleaning}
                    checked={!!cacheChecked[c.id]}
                    onchange={(e) => {
                      cacheChecked = { ...cacheChecked, [c.id]: e.currentTarget.checked };
                    }}
                    class="mt-1 h-4 w-4 accent-accent"
                  />
                {:else}
                  <CheckCircle2 size={15} class="mt-1 shrink-0 text-ink-subtle" />
                {/if}
                <div class="min-w-0 space-y-0.5">
                  <div class="flex flex-wrap items-center gap-2">
                    <span class="text-[13px] font-medium text-ink">{c.label}</span>
                    {#if cacheCategoryBadge(c.category)}
                      {@const cb = cacheCategoryBadge(c.category)!}
                      <span class="rounded-full px-2 py-0.5 text-[10px] font-medium {cb.cls}">{cb.label}</span>
                    {/if}
                    {#if c.safeDefault && c.canClean && c.id !== 'recycle_bin'}
                      <span class="rounded-full bg-ok/15 px-2 py-0.5 text-[10.5px] text-ok">推荐</span>
                    {/if}
                    {#if c.needsElevation}
                      <span class="rounded-full bg-warn/15 px-2 py-0.5 text-[10.5px] text-warn">需管理员</span>
                    {/if}
                  </div>
                  <p class="text-[12px] text-ink-subtle">{c.friendlyDesc}</p>
                  {#if !isSimple}
                    <div class="truncate font-mono text-[11px] text-ink-subtle">
                      {c.path} · {c.fileCount} 个文件 · {c.advice}
                    </div>
                  {/if}
                </div>
              </label>
              <div class="flex shrink-0 items-center gap-2.5 text-right">
                {#if !c.canClean && c.category === 'readonly_app' && c.path}
                  <button
                    type="button"
                    onclick={() => void api.revealInExplorer(c.path)}
                    class="inline-flex items-center gap-1 rounded-md border border-border bg-panel px-2 py-1 text-[11px] text-ink hover:border-accent/50 cursor-pointer"
                    title="在资源管理器中手动查看"
                  >
                    <FolderOpen size={12} />
                    <span>打开目录</span>
                  </button>
                {/if}
                <div>
                  <div class="font-mono text-[13.5px] font-semibold {c.sizeBytes > 200 * 1024 * 1024 ? 'text-warn' : 'text-ink'}">
                    {formatBytes(c.sizeBytes)}
                  </div>
                  {#if isSimple}
                    <div class="text-[10.5px] text-ink-subtle">{c.advice}</div>
                  {/if}
                </div>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </div>

  <!-- TAB 4: Continuous Memory Monitor & Auto-Release Guard -->
  {:else if tab === 'memory'}
    <MemoryMonitorPanel {isSimple} />

  <!-- TAB 5: Smart CPU Anti-Stutter Guard & Diagnosis -->
  {:else}
    <CpuGuardPanel {isSimple} />
  {/if}
</div>
