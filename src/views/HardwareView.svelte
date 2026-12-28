<script lang="ts">
  import { onMount } from 'svelte';
  import StoragePanel from '../components/panels/StoragePanel.svelte';
  import {
    Cpu,
    FolderSearch,
    HardDrive,
    MemoryStick,
    RefreshCw,
    Sparkles,
    Star,
    Thermometer,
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
      simpleLabel: '空间都去哪了',
      desc: '按用途查看磁盘、文件夹和大文件占用，了解怎样处理',
    },
    {
      id: 'caches',
      label: '磁盘空间与缓存清理',
      simpleLabel: '磁盘空间与缓存清理',
      desc: '按清理影响分组，查看每项的用途和清理后果',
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
  $effect(() => {
    appStore.visibleTab = tab;
    return () => { appStore.visibleTab = null; };
  });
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
                      disabled={taskStore.spaceLoading || taskStore.cacheCleaning}
                      onclick={() => {
                        if (!taskStore.selectStorageDrive(v.driveLetter + ':')) return;
                        appStore.navigate('hardware', 'space');
                        void taskStore.runDiskSpaceScan(v.driveLetter + ':\\');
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

  {:else if tab === 'space' || tab === 'caches'}
    <StoragePanel section={tab} />

  <!-- TAB 4: Continuous Memory Monitor & Auto-Release Guard -->
  {:else if tab === 'memory'}
    <MemoryMonitorPanel {isSimple} />

  <!-- TAB 5: Smart CPU Anti-Stutter Guard & Diagnosis -->
  {:else}
    <CpuGuardPanel {isSimple} />
  {/if}
</div>
