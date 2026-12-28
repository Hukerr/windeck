<script lang="ts">
  import { onMount } from 'svelte';
  import {
    AlertTriangle,
    ArrowUpCircle,
    BrushCleaning,
    CheckCircle2,
    Cpu,
    Download,
    FolderOpen,
    Globe,
    HardDrive,
    Layers,
    Loader2,
    Package,
    RefreshCw,
    Search,
    ShieldAlert,
    Star,
    Trash2,
    Upload,
    XCircle,
  } from 'lucide-svelte';
  import ModeToggle from '../components/ModeToggle.svelte';
  import AppCleanupPanel from '../components/panels/AppCleanupPanel.svelte';
  import DefaultBrowserPanel from '../components/panels/DefaultBrowserPanel.svelte';
  import UwpDebloatPanel from '../components/panels/UwpDebloatPanel.svelte';
  import { api, formatApiError } from '../lib/api';
  import { formatBytes } from '../lib/format';
  import { appStore } from '../lib/stores/app.svelte';
  import type {
    DriverPackageItem,
    DriverStoreSnapshot,
    FeaturesRuntimesSnapshot,
    InstalledAppItem,
    WingetExportPreview,
    WingetSearchItem,
    WingetUpgradeItem,
  } from '../lib/types';

  type TabId = 'apps' | 'cleanup' | 'browser' | 'uwp' | 'drivers' | 'features';
  let tab = $state<TabId>('apps');
  let isSimple = $derived(appStore.settings.uiMode === 'simple');

  // Apps & WinGet
  let apps = $state<InstalledAppItem[]>([]);
  let appsLoading = $state(false);
  let appQuery = $state('');
  let upgrades = $state<WingetUpgradeItem[]>([]);
  let upgradesLoading = $state(false);
  let upgradesChecked = $state(false);
  let selectedUpgrades = $state<Record<string, boolean>>({});
  let storeQuery = $state('');
  let storeResults = $state<WingetSearchItem[]>([]);
  let storeSearching = $state(false);
  let busyId = $state<string | null>(null);
  let batchRunning = $state(false);
  let exportBusy = $state(false);
  let importPreview = $state<WingetExportPreview | null>(null);
  let importChecked = $state<Record<string, boolean>>({});
  let importRunning = $state(false);
  let drvExportBusy = $state(false);

  // DriverStore
  let drvSnap = $state<DriverStoreSnapshot | null>(null);
  let drvLoading = $state(false);
  let drvFilter = $state<'unused' | 'superseded' | 'all'>('unused');
  let drvQuery = $state('');
  let confirmDrv = $state<DriverPackageItem | null>(null);

  // Features & Runtimes
  let featSnap = $state<FeaturesRuntimesSnapshot | null>(null);
  let featLoading = $state(false);

  let filteredApps = $derived.by(() => {
    const q = appQuery.trim().toLowerCase();
    if (!q) return apps;
    return apps.filter(
      (a) =>
        a.name.toLowerCase().includes(q) ||
        a.publisher.toLowerCase().includes(q) ||
        a.version.toLowerCase().includes(q),
    );
  });

  let filteredDrivers = $derived.by(() => {
    const list = drvSnap?.drivers ?? [];
    const q = drvQuery.trim().toLowerCase();
    return list.filter((d) => {
      if (drvFilter === 'unused' && d.isInUse) return false;
      if (drvFilter === 'superseded' && !d.superseded) return false;
      if (!q) return true;
      return (
        d.provider.toLowerCase().includes(q) ||
        d.classLabel.toLowerCase().includes(q) ||
        d.originalName.toLowerCase().includes(q) ||
        d.publishedName.toLowerCase().includes(q) ||
        d.activeDevices.some((x) => x.toLowerCase().includes(q))
      );
    });
  });

  let selectedUpgradeCount = $derived(
    upgrades.filter((u) => selectedUpgrades[u.id]).length,
  );

  function syncRequestedTab() {
    const req = appStore.consumeTabFor('software');
    if (req === 'apps' || req === 'cleanup' || req === 'browser' || req === 'uwp' || req === 'drivers' || req === 'features') {
      tab = req;
    }
  }

  $effect(() => {
    void appStore.tabRequestNonce;
    syncRequestedTab();
  });

  $effect(() => {
    if (!appStore.inTauri) return;
    if (tab === 'apps' && apps.length === 0 && !appsLoading) void loadApps();
    if (tab === 'drivers' && !drvSnap && !drvLoading) void loadDrivers();
    if (tab === 'features' && !featSnap && !featLoading) void loadFeatures();
  });

  onMount(() => {
    syncRequestedTab();
    if (appStore.inTauri && tab === 'apps') void loadApps();
  });

  async function loadApps() {
    appsLoading = true;
    try {
      apps = await api.listInstalledApps();
    } catch (err) {
      appStore.pushToast('error', `扫描已装软件失败：${formatApiError(err)}`);
    } finally {
      appsLoading = false;
    }
  }

  async function checkUpgrades() {
    upgradesLoading = true;
    try {
      upgrades = await api.listWingetUpgrades();
      upgradesChecked = true;
      const sel: Record<string, boolean> = {};
      for (const u of upgrades) sel[u.id] = true;
      selectedUpgrades = sel;
      appStore.pushToast(
        'info',
        upgrades.length > 0
          ? `检测到 ${upgrades.length} 款软件有可用更新`
          : '太棒了，当前 WinGet 托管软件均为最新版',
      );
    } catch (err) {
      appStore.pushToast('error', `检查更新失败：${formatApiError(err)}`);
    } finally {
      upgradesLoading = false;
    }
  }

  async function searchStore() {
    const q = storeQuery.trim();
    if (!q) return;
    storeSearching = true;
    try {
      storeResults = await api.searchWingetPackages(q);
      if (storeResults.length === 0) {
        appStore.pushToast('info', `未在 WinGet 官方源找到「${q}」`);
      }
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      storeSearching = false;
    }
  }

  async function runWinget(op: 'upgrade' | 'install' | 'uninstall', packageId: string, name: string) {
    busyId = `${op}:${packageId}`;
    appStore.busyLabel = `正在通过 WinGet ${op === 'upgrade' ? '升级' : op === 'install' ? '安装' : '卸载'} ${name}…`;
    try {
      const res = await api.executeAction('software.winget.op', { op, packageId, name });
      appStore.pushToast('ok', res.message);
      if (op === 'upgrade') {
        upgrades = upgrades.filter((u) => u.id !== packageId);
      }
      void loadApps();
      void appStore.refreshAudits();
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      busyId = null;
      appStore.busyLabel = null;
    }
  }

  async function upgradeSelectedBatch() {
    const targets = upgrades.filter((u) => selectedUpgrades[u.id]);
    if (targets.length === 0) return;
    batchRunning = true;
    let ok = 0;
    let fail = 0;
    for (let i = 0; i < targets.length; i++) {
      const t = targets[i];
      appStore.busyLabel = `批量升级 (${i + 1}/${targets.length})：${t.name}…`;
      try {
        await api.executeAction('software.winget.op', {
          op: 'upgrade',
          packageId: t.id,
          name: t.name,
        });
        ok++;
        upgrades = upgrades.filter((u) => u.id !== t.id);
      } catch {
        fail++;
      }
    }
    batchRunning = false;
    appStore.busyLabel = null;
    appStore.pushToast(
      fail === 0 ? 'ok' : 'warn',
      `批量升级完成：成功 ${ok} 款${fail > 0 ? `，失败 ${fail} 款（部分软件需关闭主程序或手动更新）` : ''}`,
    );
    void loadApps();
    void appStore.refreshAudits();
  }

  async function loadDrivers() {
    drvLoading = true;
    try {
      drvSnap = await api.listDriverStore();
    } catch (err) {
      appStore.pushToast('error', `扫描驱动仓库失败：${formatApiError(err)}`);
    } finally {
      drvLoading = false;
    }
  }

  async function deleteDriver(d: DriverPackageItem) {
    confirmDrv = null;
    busyId = d.publishedName;
    appStore.busyLabel = `正在清理旧驱动 ${d.publishedName}…`;
    try {
      const res = await api.executeAction('software.driver.delete', {
        publishedName: d.publishedName,
      });
      appStore.pushToast('ok', res.message);
      await Promise.all([loadDrivers(), appStore.refreshElevation(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      busyId = null;
      appStore.busyLabel = null;
    }
  }

  async function loadFeatures() {
    featLoading = true;
    try {
      featSnap = await api.getFeaturesAndRuntimes();
    } catch (err) {
      appStore.pushToast('error', `读取可选功能与运行库失败：${formatApiError(err)}`);
    } finally {
      featLoading = false;
    }
  }

  async function toggleFeature(name: string, label: string, enable: boolean) {
    busyId = name;
    appStore.busyLabel = `正在${enable ? '启用' : '关闭'}「${label}」（DISM 耗时约 10–30 秒）…`;
    try {
      const res = await api.executeAction('software.feature.toggle', {
        featureName: name,
        enable,
      });
      appStore.pushToast('ok', res.message);
      await Promise.all([loadFeatures(), appStore.refreshElevation(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      busyId = null;
      appStore.busyLabel = null;
    }
  }

  async function exportWingetList() {
    if (!appStore.inTauri || exportBusy) return;
    try {
      const dir = await api.pickPathDialog({
        pickFolder: true,
        title: '选择保存 WinGet 软件清单 (.json) 的文件夹',
      });
      if (!dir) return;
      exportBusy = true;
      appStore.busyLabel = '正在导出本机软件清单 (winget export)…';
      const res = await api.executeAction('software.winget.export', { destDir: dir });
      appStore.pushToast('ok', res.message);
      await appStore.refreshAudits();
      const fp = (res.after as { filePath?: string } | undefined)?.filePath;
      if (fp) await api.revealInExplorer(fp);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      exportBusy = false;
      appStore.busyLabel = null;
    }
  }

  async function pickImportWingetFile() {
    if (!appStore.inTauri) return;
    try {
      const path = await api.pickPathDialog({
        pickFolder: false,
        title: '选择之前导出的 WinGet 软件清单 (.json)',
        filterLabel: 'WinGet 清单 (*.json)',
        filterSpec: '*.json',
      });
      if (!path) return;
      appStore.busyLabel = '正在解析软件清单并对比本机已装软件…';
      const prev = await api.inspectWingetExportFile(path);
      importPreview = prev;
      const init: Record<string, boolean> = {};
      for (const p of prev.packages) init[p.packageId] = !p.alreadyInstalled;
      importChecked = init;
      appStore.pushToast('ok', `已载入 ${prev.totalCount} 款软件（本机缺失 ${prev.missingCount} 款）`);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function installCheckedImport() {
    if (!importPreview || importRunning) return;
    const ids = importPreview.packages
      .filter((p) => importChecked[p.packageId])
      .map((p) => p.packageId);
    if (ids.length === 0) return;
    importRunning = true;
    let ok = 0;
    let fail = 0;
    for (let i = 0; i < ids.length; i++) {
      const id = ids[i];
      appStore.busyLabel = `正在批量装回软件 (${i + 1}/${ids.length})：${id}…`;
      try {
        await api.executeAction('software.winget.op', { op: 'install', packageId: id, name: id });
        ok++;
      } catch {
        fail++;
      }
    }
    importRunning = false;
    appStore.busyLabel = null;
    appStore.pushToast(
      fail === 0 ? 'ok' : 'warn',
      `装机清单批量安装完成：成功 ${ok} 款${fail > 0 ? `，失败 ${fail} 款（可检查审计日志）` : ''}`,
    );
    await Promise.all([loadApps(), appStore.refreshAudits()]);
  }

  async function exportAllDrivers() {
    if (!appStore.inTauri || drvExportBusy) return;
    try {
      const dir = await api.pickPathDialog({
        pickFolder: true,
        title: '选择备份全部第三方驱动的目标子文件夹（勿选盘符根目录）',
      });
      if (!dir) return;
      drvExportBusy = true;
      appStore.busyLabel = '正在导出本机全部第三方驱动（pnputil，约 10–60 秒）…';
      const res = await api.executeAction('software.driver.export', { destDir: dir });
      appStore.pushToast('ok', res.message);
      await Promise.all([appStore.refreshElevation(), appStore.refreshAudits()]);
      await api.revealInExplorer(dir);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      drvExportBusy = false;
      appStore.busyLabel = null;
    }
  }

  const tabMeta: { id: TabId; label: string; simpleLabel: string; desc: string }[] = [
    {
      id: 'apps',
      label: 'WinGet 软件与装机迁移',
      simpleLabel: '软件升级与迁移',
      desc: '用微软官方 WinGet 一键检查更新、安装正版软件，或导出/导入装机清单',
    },
    {
      id: 'cleanup',
      label: '应用清理与卸载',
      simpleLabel: '应用清理与卸载',
      desc: '按应用查看缓存占用，确认清理目录，或搜索和卸载已安装的桌面软件',
    },
    {
      id: 'browser',
      label: '默认浏览器',
      simpleLabel: '默认浏览器',
      desc: '查看网页链接由哪个浏览器打开，选择浏览器并在 Windows 中确认更改',
    },
    {
      id: 'uwp',
      label: '预装 UWP 应用卸载',
      simpleLabel: '卸载系统预装软件',
      desc: '安全精简微软预装冗余应用（Copilot、资讯、天气、纸牌等），核心组件已硬锁定',
    },
    {
      id: 'drivers',
      label: 'DriverStore 驱动备份与清理',
      simpleLabel: '驱动备份与清理',
      desc: '一键备份全部第三方驱动方便重装系统，并安全清理更新残留的旧驱动包',
    },
    {
      id: 'features',
      label: '可选功能与运行库',
      simpleLabel: '系统组件与游戏运行库',
      desc: '开关 WSL/沙盒/Hyper-V，一键体检 VC++、.NET、DirectX 缺失',
    },
  ];
  $effect(() => {
    appStore.visibleTab = tab;
    return () => { appStore.visibleTab = null; };
  });
</script>

<div class="mx-auto {isSimple ? 'max-w-5xl space-y-4' : 'max-w-6xl space-y-5'}" data-qs-busy={busyId || batchRunning || importPreview || importRunning || exportBusy || drvExportBusy || confirmDrv || selectedUpgradeCount ? true : undefined}>
  <!-- Header & Sub-tabs (hidden in focused Hub drill-down mode) -->
  {#if !appStore.isFocusedDetail}
  <div class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-panel p-4">
    <div>
      <h2 class="text-[16px] font-semibold text-ink">
        {isSimple ? '软件升级、旧驱动清理与运行库' : '软件、驱动与 Windows 组件'}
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
            route: 'software',
            tab: m.id,
            label: m.simpleLabel,
            desc: m.desc,
          });
        }}
        class="flex items-center gap-1 rounded-lg border border-border bg-surface px-2.5 py-1.5 text-[12px] text-ink-muted hover:text-ink cursor-pointer"
        title="收藏当前子功能到首页"
      >
        <Star
          size={13}
          class={appStore.isFavorite('software', tab) ? 'text-warn' : ''}
          fill={appStore.isFavorite('software', tab) ? 'currentColor' : 'none'}
        />
        <span>{appStore.isFavorite('software', tab) ? '已收藏' : '收藏'}</span>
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
        {#if item.id === 'apps'}
          <Package size={14} />
        {:else if item.id === 'cleanup'}
          <BrushCleaning size={14} />
        {:else if item.id === 'browser'}
          <Globe size={14} />
        {:else if item.id === 'uwp'}
          <Trash2 size={14} />
        {:else if item.id === 'drivers'}
          <HardDrive size={14} />
        {:else}
          <Layers size={14} />
        {/if}
        <span>{isSimple ? item.simpleLabel : item.label}</span>
      </button>
    {/each}
  </div>
  {/if}

  <!-- TAB 1: WinGet Software Manager -->
  {#if tab === 'apps'}
    <!-- Updates Card -->
    <div class="rounded-xl border border-border bg-panel p-4 space-y-3">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h3 class="text-[14px] font-semibold text-ink">一键检查与批量升级（WinGet 官方源）</h3>
          <p class="text-[12px] text-ink-subtle">
            按需检查已安装软件的新版本，勾选后静默批量升级，绝不捆绑流氓插件。
          </p>
        </div>
        <div class="flex items-center gap-2">
          {#if upgrades.length > 0}
            <button
              type="button"
              onclick={upgradeSelectedBatch}
              disabled={batchRunning || selectedUpgradeCount === 0}
              class="flex items-center gap-1.5 rounded-lg bg-accent px-3 py-1.5 text-[12.5px] font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
            >
              <ArrowUpCircle size={14} />
              <span>一键升级已选 ({selectedUpgradeCount})</span>
            </button>
          {/if}
          <button
            type="button"
            onclick={checkUpgrades}
            disabled={upgradesLoading || !appStore.inTauri}
            class="flex items-center gap-1.5 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12.5px] font-medium text-ink hover:border-border-strong disabled:opacity-50 cursor-pointer"
          >
            <RefreshCw size={13.5} class={upgradesLoading ? 'animate-spin' : ''} />
            <span>{upgradesLoading ? '检查中…' : '检查可用更新'}</span>
          </button>
        </div>
      </div>

      {#if upgradesChecked && upgrades.length === 0}
        <div class="flex items-center gap-2 rounded-lg border border-ok/30 bg-ok/10 px-3.5 py-2.5 text-[12.5px] text-ok">
          <CheckCircle2 size={15} />
          <span>当前 WinGet 可识别的软件均已是最新版本。</span>
        </div>
      {:else if upgrades.length > 0}
        <div class="divide-y divide-border overflow-hidden rounded-lg border border-border">
          {#each upgrades as u (u.id)}
            <div class="flex flex-wrap items-center justify-between gap-3 bg-surface/40 px-3.5 py-2.5">
              <label class="flex min-w-0 flex-1 items-center gap-2.5 cursor-pointer">
                <input
                  type="checkbox"
                  checked={!!selectedUpgrades[u.id]}
                  onchange={(e) => {
                    selectedUpgrades = { ...selectedUpgrades, [u.id]: e.currentTarget.checked };
                  }}
                  class="h-4 w-4 accent-accent"
                />
                <div class="min-w-0">
                  <div class="truncate text-[13px] font-medium text-ink">{u.name}</div>
                  <div class="flex flex-wrap items-center gap-2 text-[11.5px] text-ink-subtle">
                    <span>{u.currentVersion} → <strong class="text-ok">{u.availableVersion}</strong></span>
                    {#if !isSimple}
                      <code class="font-mono text-[11px]">{u.id}</code>
                    {/if}
                  </div>
                </div>
              </label>
              <button
                type="button"
                onclick={() => void runWinget('upgrade', u.id, u.name)}
                disabled={busyId !== null || batchRunning}
                class="rounded-md border border-accent/40 bg-accent-soft px-2.5 py-1 text-[12px] font-medium text-accent hover:bg-accent hover:text-white disabled:opacity-50 cursor-pointer"
              >
                {busyId === `upgrade:${u.id}` ? '升级中…' : '升级'}
              </button>
            </div>
          {/each}
        </div>
      {/if}
    </div>

    <!-- Search & Install -->
    <div class="rounded-xl border border-border bg-panel p-4 space-y-3">
      <div>
        <h3 class="text-[14px] font-semibold text-ink">正版软件直装（搜索微软 WinGet 库）</h3>
        <p class="text-[12px] text-ink-subtle">
          输入软件名（如 7zip、Everything、PotPlayer、PowerToys、VSCode）直接从官方源静默安装。
        </p>
      </div>
      <div class="flex gap-2">
        <div class="relative flex-1">
          <Search size={14} class="absolute left-3 top-1/2 -translate-y-1/2 text-ink-subtle" />
          <input
            bind:value={storeQuery}
            onkeydown={(e) => e.key === 'Enter' && void searchStore()}
            type="text"
            placeholder="搜索要安装的软件名或英文名…"
            class="w-full rounded-lg border border-border bg-surface py-1.5 pl-9 pr-3 text-[13px] text-ink outline-none focus:border-accent"
          />
        </div>
        <button
          type="button"
          onclick={searchStore}
          disabled={storeSearching || !storeQuery.trim()}
          class="flex items-center gap-1.5 rounded-lg bg-accent px-4 py-1.5 text-[12.5px] font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
        >
          {#if storeSearching}
            <Loader2 size={14} class="animate-spin" />
          {/if}
          <span>搜索</span>
        </button>
      </div>
      {#if storeResults.length > 0}
        <div class="divide-y divide-border overflow-hidden rounded-lg border border-border">
          {#each storeResults as s (s.id)}
            <div class="flex items-center justify-between gap-3 px-3.5 py-2 text-[12.5px]">
              <div class="min-w-0">
                <div class="truncate font-medium text-ink">{s.name}</div>
                <div class="text-[11px] text-ink-subtle">
                  版本 {s.version}
                  {#if !isSimple}· <code class="font-mono">{s.id}</code>{/if}
                </div>
              </div>
              <button
                type="button"
                onclick={() => void runWinget('install', s.id, s.name)}
                disabled={busyId !== null}
                class="flex shrink-0 items-center gap-1 rounded-md border border-ok/40 bg-ok/10 px-2.5 py-1 text-[12px] font-medium text-ok hover:bg-ok hover:text-white disabled:opacity-50 cursor-pointer"
              >
                <Download size={12.5} />
                <span>{busyId === `install:${s.id}` ? '安装中…' : '安装'}</span>
              </button>
            </div>
          {/each}
        </div>
      {/if}
    </div>

    <!-- Installed Software Inventory -->
    <div class="rounded-xl border border-border bg-panel p-4 space-y-3">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h3 class="text-[14px] font-semibold text-ink">本机已安装软件（{apps.length} 款）</h3>
          <p class="text-[12px] text-ink-subtle">快速扫描注册表软件清单，可一键定位安装目录。</p>
        </div>
        <div class="flex items-center gap-2">
          <button type="button" class="cursor-pointer text-[12px] font-medium text-accent hover:underline"
            onclick={() => appStore.navigate('software', 'cleanup')}>应用清理与卸载</button>
          <input
            bind:value={appQuery}
            type="text"
            placeholder="筛选名称 / 厂商…"
            class="w-48 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12.5px] text-ink outline-none focus:border-accent"
          />
          <button
            type="button"
            onclick={loadApps}
            disabled={appsLoading}
            class="rounded-lg border border-border bg-surface p-1.5 text-ink-muted hover:text-ink cursor-pointer"
            title="重新扫描"
          >
            <RefreshCw size={14} class={appsLoading ? 'animate-spin' : ''} />
          </button>
        </div>
      </div>

      {#if appsLoading}
        <div class="py-10 text-center text-[13px] text-ink-subtle">正在读取已安装软件列表…</div>
      {:else}
        <div class="max-h-96 overflow-y-auto divide-y divide-border rounded-lg border border-border">
          {#each filteredApps as a (a.registrationId)}
            <div class="flex items-center justify-between gap-3 px-3.5 py-2 hover:bg-surface/60">
              <div class="min-w-0 flex-1">
                <div class="truncate text-[13px] font-medium text-ink">{a.name}</div>
                <div class="flex flex-wrap items-center gap-2 text-[11px] text-ink-subtle">
                  {#if a.version}<span>v{a.version}</span>{/if}
                  {#if a.publisher}<span>· {a.publisher}</span>{/if}
                  {#if !isSimple}<span>· {a.scope}</span>{/if}
                </div>
              </div>
              {#if a.installLocation}
                <button
                  type="button"
                  onclick={() => void api.revealInExplorer(a.installLocation)}
                  class="flex shrink-0 items-center gap-1 rounded-md border border-border bg-surface px-2 py-1 text-[11.5px] text-ink-muted hover:text-ink cursor-pointer"
                  title="在资源管理器中打开安装目录"
                >
                  <FolderOpen size={12} />
                  <span>目录</span>
                </button>
              {/if}
            </div>
          {/each}
        </div>
        {#if filteredApps.length === 0}
          <p class="py-4 text-center text-[13px] text-ink-subtle">没有匹配的应用</p>
        {/if}
      {/if}
    </div>

    <!-- WinGet Export / Migration Card -->
    <div class="rounded-xl border border-border bg-panel p-4 space-y-3">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h3 class="text-[14px] font-semibold text-ink">
            {isSimple ? '重装系统迁移包（导出 / 恢复常用软件）' : 'WinGet 软件清单导出与批量导入'}
          </h3>
          <p class="text-[12px] text-ink-subtle">
            把当前电脑已装软件导出成一个 JSON 清单；重装系统或换新电脑时导入并勾选，即可一键自动装回。
          </p>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onclick={exportWingetList}
            disabled={exportBusy || !appStore.inTauri}
            class="flex items-center gap-1.5 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12px] font-medium text-ink hover:border-accent/50 disabled:opacity-50 cursor-pointer"
          >
            <Download size={13.5} />
            <span>{exportBusy ? '导出中…' : '导出软件清单'}</span>
          </button>
          <button
            type="button"
            onclick={pickImportWingetFile}
            disabled={importRunning || !appStore.inTauri}
            class="flex items-center gap-1.5 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12px] font-medium text-ink hover:border-accent/50 disabled:opacity-50 cursor-pointer"
          >
            <Upload size={13.5} />
            <span>导入清单预览</span>
          </button>
        </div>
      </div>

      {#if importPreview}
        {@const checkedCount = importPreview.packages.filter((p) => importChecked[p.packageId]).length}
        <div class="space-y-2.5 rounded-lg border border-border bg-surface/50 p-3">
          <div class="flex flex-wrap items-center justify-between gap-2 text-[12px]">
            <span class="text-ink">
              共 <strong>{importPreview.totalCount}</strong> 款（缺失 <strong class="text-accent">{importPreview.missingCount}</strong> 款）
            </span>
            <div class="flex items-center gap-2">
              <button
                type="button"
                onclick={() => (importPreview = null)}
                class="rounded border border-border bg-panel px-2 py-1 text-[11px] text-ink-subtle hover:text-ink cursor-pointer"
              >
                关闭预览
              </button>
              <button
                type="button"
                onclick={installCheckedImport}
                disabled={importRunning || checkedCount === 0}
                class="rounded-md bg-accent px-3 py-1 text-[11.5px] font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
              >
                {importRunning ? '批量安装中…' : `安装已勾选 (${checkedCount})`}
              </button>
            </div>
          </div>
          <div class="grid max-h-52 gap-1.5 overflow-y-auto sm:grid-cols-2">
            {#each importPreview.packages as p (p.packageId)}
              <label class="flex cursor-pointer items-center justify-between gap-2 rounded-md border border-border bg-panel px-2.5 py-1.5 text-[11.5px]">
                <span class="flex min-w-0 items-center gap-2">
                  <input
                    type="checkbox"
                    checked={!!importChecked[p.packageId]}
                    onchange={(e) => (importChecked = { ...importChecked, [p.packageId]: e.currentTarget.checked })}
                    class="h-3.5 w-3.5 accent-accent"
                  />
                  <span class="truncate font-mono text-ink">{p.packageId}</span>
                </span>
                <span class="shrink-0 rounded-full px-1.5 py-0.5 text-[10px] {p.alreadyInstalled ? 'bg-ok/15 text-ok' : 'bg-accent-soft text-accent'}">
                  {p.alreadyInstalled ? '已装' : '待装'}
                </span>
              </label>
            {/each}
          </div>
        </div>
      {/if}
    </div>

  {:else if tab === 'cleanup'}
    <AppCleanupPanel onApps={(items) => { apps = items; }} />
  {:else if tab === 'browser'}
    <DefaultBrowserPanel />

  <!-- Pre-installed UWP Debloat -->
  {:else if tab === 'uwp'}
    <UwpDebloatPanel />

  <!-- TAB 2: DriverStore Old Driver Cleaner -->
  {:else if tab === 'drivers'}
    <div class="rounded-xl border border-border bg-panel p-4 space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h3 class="text-[14px] font-semibold text-ink">
            {isSimple ? '显卡 / 主板旧版驱动清理' : 'Windows DriverStore 第三方驱动仓库'}
          </h3>
          <p class="text-[12px] text-ink-subtle">
            每次更新 NVIDIA 显卡或主板驱动，Windows 都会把旧安装包留在 C 盘。当前正在使用的驱动已硬锁定，无法误删。
          </p>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <button
            type="button"
            onclick={exportAllDrivers}
            disabled={drvExportBusy || !appStore.inTauri}
            class="flex items-center gap-1.5 rounded-lg bg-accent px-3 py-1.5 text-[12.5px] font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
          >
            <Download size={13.5} />
            <span>{drvExportBusy ? '备份导出中…' : '一键备份全部驱动'}</span>
          </button>
          <button
            type="button"
            onclick={loadDrivers}
            disabled={drvLoading}
            class="flex items-center gap-1.5 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12.5px] font-medium text-ink hover:border-border-strong cursor-pointer"
          >
            <RefreshCw size={13.5} class={drvLoading ? 'animate-spin' : ''} />
            <span>重新扫描</span>
          </button>
        </div>
      </div>

      {#if drvSnap}
        <div class="grid gap-3 sm:grid-cols-3">
          <div class="rounded-lg border border-border bg-surface/60 p-3">
            <div class="text-[11.5px] text-ink-subtle">第三方驱动包总数</div>
            <div class="mt-1 text-[18px] font-semibold text-ink">{drvSnap.drivers.length} 个</div>
          </div>
          <div class="rounded-lg border border-border bg-surface/60 p-3">
            <div class="text-[11.5px] text-ink-subtle">当前未使用 / 旧版</div>
            <div class="mt-1 text-[18px] font-semibold text-warn">{drvSnap.unusedCount} 个</div>
          </div>
          <div class="rounded-lg border border-border bg-surface/60 p-3">
            <div class="text-[11.5px] text-ink-subtle">预计可释放参考空间</div>
            <div class="mt-1 text-[18px] font-semibold text-accent">
              {formatBytes(drvSnap.reclaimableBytes)}
            </div>
          </div>
        </div>

        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-1 rounded-lg border border-border bg-surface p-0.5 text-[12px]">
            <button
              type="button"
              onclick={() => (drvFilter = 'unused')}
              class="rounded-md px-2.5 py-1 font-medium cursor-pointer {drvFilter === 'unused'
                ? 'bg-panel text-ink shadow-2xs'
                : 'text-ink-subtle'}"
            >
              可清理（未使用）
            </button>
            <button
              type="button"
              onclick={() => (drvFilter = 'superseded')}
              class="rounded-md px-2.5 py-1 font-medium cursor-pointer {drvFilter === 'superseded'
                ? 'bg-panel text-warn shadow-2xs'
                : 'text-ink-subtle'}"
            >
              明确有新版替代
            </button>
            <button
              type="button"
              onclick={() => (drvFilter = 'all')}
              class="rounded-md px-2.5 py-1 font-medium cursor-pointer {drvFilter === 'all'
                ? 'bg-panel text-ink shadow-2xs'
                : 'text-ink-subtle'}"
            >
              全部驱动
            </button>
          </div>
          <input
            bind:value={drvQuery}
            type="text"
            placeholder="搜索厂商（如 NVIDIA / Intel / Realtek）…"
            class="w-60 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12.5px] text-ink outline-none focus:border-accent"
          />
        </div>

        {#if filteredDrivers.length === 0}
          <div class="py-8 text-center text-[13px] text-ink-subtle">当前筛选条件下没有驱动包。</div>
        {:else}
          <div class="max-h-[460px] overflow-y-auto divide-y divide-border rounded-lg border border-border">
            {#each filteredDrivers as d (d.publishedName)}
              <div class="flex flex-wrap items-center justify-between gap-3 px-3.5 py-2.5">
                <div class="min-w-0 flex-1 space-y-0.5">
                  <div class="flex flex-wrap items-center gap-2">
                    <span class="text-[13px] font-medium text-ink">
                      {d.classLabel} · {d.provider}
                    </span>
                    {#if d.isInUse}
                      <span class="rounded-full bg-ok/15 px-2 py-0.5 text-[10.5px] font-medium text-ok">
                        使用中（已保护）
                      </span>
                    {:else if d.superseded}
                      <span class="rounded-full bg-warn/15 px-2 py-0.5 text-[10.5px] font-medium text-warn">
                        旧版残留（推荐清理）
                      </span>
                    {:else}
                      <span class="rounded-full bg-surface px-2 py-0.5 text-[10.5px] text-ink-subtle ring-1 ring-border">
                        当前未连接/未使用
                      </span>
                    {/if}
                  </div>
                  <div class="flex flex-wrap items-center gap-2 text-[11.5px] text-ink-subtle">
                    <span>版本 {d.version || '未知'}</span>
                    {#if d.date}<span>· {d.date}</span>{/if}
                    {#if d.sizeBytes > 0}<span>· 约 {formatBytes(d.sizeBytes)}</span>{/if}
                    {#if !isSimple}
                      <code class="font-mono text-[11px]">{d.publishedName} ({d.originalName})</code>
                    {/if}
                  </div>
                  {#if d.activeDevices.length > 0 && !isSimple}
                    <div class="truncate text-[11px] text-ink-subtle">
                      关联设备：{d.activeDevices.join(' / ')}
                    </div>
                  {/if}
                </div>
                {#if d.isInUse}
                  <span class="text-[11.5px] text-ink-subtle">禁止删除</span>
                {:else}
                  <button
                    type="button"
                    onclick={() => (confirmDrv = d)}
                    disabled={busyId !== null}
                    class="flex items-center gap-1 rounded-md border border-danger/40 bg-danger/10 px-2.5 py-1 text-[12px] font-medium text-danger hover:bg-danger hover:text-white disabled:opacity-50 cursor-pointer"
                  >
                    <Trash2 size={12.5} />
                    <span>删除</span>
                  </button>
                {/if}
              </div>
            {/each}
          </div>
        {/if}
      {:else if drvLoading}
        <div class="py-10 text-center text-[13px] text-ink-subtle">正在扫描 Windows DriverStore 与活动设备…</div>
      {/if}
    </div>

  <!-- TAB 3: Optional Features & Runtimes -->
  {:else}
    {#if featLoading && !featSnap}
      <div class="rounded-xl border border-border bg-panel py-12 text-center text-[13px] text-ink-subtle">
        正在检测 Windows 可选功能与常用运行库…
      </div>
    {:else if featSnap}
      <!-- Runtimes -->
      <div class="rounded-xl border border-border bg-panel p-4 space-y-3">
        <div class="flex items-center justify-between">
          <div>
            <h3 class="text-[14px] font-semibold text-ink">游戏与软件运行库体检（VC++ / .NET / DirectX）</h3>
            <p class="text-[12px] text-ink-subtle">
              遇到程序提示“缺少 VCRUNTIME / msvcp / d3dx9 / .NET”时，可在此一键通过微软官方源补齐。
            </p>
          </div>
          <button
            type="button"
            onclick={loadFeatures}
            disabled={featLoading}
            class="rounded-lg border border-border bg-surface p-1.5 text-ink-muted hover:text-ink cursor-pointer"
          >
            <RefreshCw size={14} class={featLoading ? 'animate-spin' : ''} />
          </button>
        </div>
        <div class="grid gap-2.5 md:grid-cols-2">
          {#each featSnap.runtimes as rt (rt.id)}
            <div class="flex items-start justify-between gap-3 rounded-lg border border-border bg-surface/50 p-3">
              <div class="min-w-0 space-y-1">
                <div class="flex items-center gap-1.5">
                  {#if rt.installed}
                    <CheckCircle2 size={14} class="shrink-0 text-ok" />
                  {:else}
                    <XCircle size={14} class="shrink-0 text-warn" />
                  {/if}
                  <span class="text-[13px] font-medium text-ink">{rt.label}</span>
                </div>
                <p class="text-[11.5px] text-ink-subtle">{rt.friendlyDesc}</p>
                <div class="text-[11px] font-mono text-ink-muted">{rt.versionDetail}</div>
              </div>
              {#if !rt.installed && rt.wingetId && featSnap.wingetAvailable}
                <button
                  type="button"
                  onclick={() => void runWinget('install', rt.wingetId!, rt.label)}
                  disabled={busyId !== null}
                  class="shrink-0 rounded-md bg-accent px-2.5 py-1 text-[11.5px] font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
                >
                  一键补装
                </button>
              {/if}
            </div>
          {/each}
        </div>
      </div>

      <!-- Optional Features -->
      <div class="rounded-xl border border-border bg-panel p-4 space-y-3">
        <div class="flex items-center gap-2">
          <Cpu size={15} class="text-accent" />
          <div>
            <h3 class="text-[14px] font-semibold text-ink">Windows 常用可选功能开关</h3>
            <p class="text-[12px] text-ink-subtle">
              所有改动走 DISM 并自动记录审计快照，可一键回滚；虚拟化类功能切换后建议重启生效。
            </p>
          </div>
        </div>
        <div class="divide-y divide-border overflow-hidden rounded-lg border border-border">
          {#each featSnap.features as f (f.name)}
            <div class="flex flex-wrap items-center justify-between gap-3 px-3.5 py-3">
              <div class="min-w-0 flex-1 space-y-0.5">
                <div class="flex flex-wrap items-center gap-2">
                  <span class="text-[13px] font-medium text-ink">{f.label}</span>
                  <span
                    class="rounded-full px-2 py-0.5 text-[10.5px] font-medium {f.enabled
                      ? 'bg-ok/15 text-ok'
                      : 'bg-surface text-ink-subtle ring-1 ring-border'}"
                  >
                    {f.rawState}
                  </span>
                  {#if f.needsReboot}
                    <span class="text-[10.5px] text-warn">需重启生效</span>
                  {/if}
                </div>
                <p class="text-[12px] text-ink-subtle">{f.friendlyDesc}</p>
                {#if !isSimple}
                  <code class="text-[11px] font-mono text-ink-subtle">FeatureName: {f.name}</code>
                {/if}
              </div>
              <button
                type="button"
                onclick={() => void toggleFeature(f.name, f.label, !f.enabled)}
                disabled={!f.safeToggle || busyId !== null}
                class="rounded-lg px-3 py-1.5 text-[12px] font-medium transition-colors disabled:opacity-40 cursor-pointer {f.enabled
                  ? 'border border-border bg-surface text-ink-muted hover:border-danger/50 hover:text-danger'
                  : 'bg-accent text-white hover:opacity-90'}"
              >
                {busyId === f.name ? '处理中…' : f.enabled ? '关闭' : '开启'}
              </button>
            </div>
          {/each}
        </div>
      </div>
    {/if}
  {/if}
</div>

<!-- Driver delete confirm modal -->
{#if confirmDrv}
  <div class="fixed inset-0 z-50 flex items-center justify-center bg-black/45 p-4 backdrop-blur-[2px]">
    <div class="w-full max-w-md rounded-xl border border-border-strong bg-panel p-5 shadow-2xl space-y-3">
      <div class="flex items-center gap-2 text-danger">
        <ShieldAlert size={18} />
        <h4 class="text-[14.5px] font-semibold">确认移除旧版驱动包？</h4>
      </div>
      <p class="text-[12.5px] text-ink-muted leading-relaxed">
        即将调用 <code class="font-mono">pnputil /delete-driver</code>（非强制模式）移除
        <strong>{confirmDrv.classLabel} · {confirmDrv.provider}</strong>（版本 {confirmDrv.version || '未知'}，
        <code class="font-mono">{confirmDrv.publishedName}</code>）。若你的某台外设（如偶尔插上的打印机/手柄）需要此驱动，以后重新插上时 Windows 会重新下载。
      </p>
      {#if !confirmDrv.superseded}
        <div class="flex items-start gap-2 rounded-lg border border-warn/30 bg-warn/10 p-2.5 text-[12px] text-warn">
          <AlertTriangle size={14} class="mt-0.5 shrink-0" />
          <span>提示：该驱动未检测到同文件名的更新版，可能是目前未插电的外设驱动，请确认后再删。</span>
        </div>
      {/if}
      <div class="flex justify-end gap-2 pt-2">
        <button
          type="button"
          onclick={() => (confirmDrv = null)}
          class="rounded-lg border border-border bg-surface px-3.5 py-1.5 text-[12.5px] text-ink cursor-pointer"
        >
          取消
        </button>
        <button
          type="button"
          onclick={() => confirmDrv && void deleteDriver(confirmDrv)}
          class="rounded-lg bg-danger px-3.5 py-1.5 text-[12.5px] font-medium text-white cursor-pointer"
        >
          确认删除
        </button>
      </div>
    </div>
  </div>
{/if}
