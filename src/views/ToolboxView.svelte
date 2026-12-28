<script lang="ts">
  import { onMount } from 'svelte';
  import {
    AppWindow,
    Box,
    Crosshair,
    Eye,
    EyeOff,
    FileKey2,
    FolderOpen,
    Maximize2,
    Minimize2,
    MousePointerClick,
    Pin,
    PinOff,
    Pipette,
    Play,
    Plus,
    RefreshCw,
    Search,
    Shield,
    Star,
    Trash2,
    Unlock,
  } from 'lucide-svelte';
  import ModeToggle from '../components/ModeToggle.svelte';
  import CursorGuardPanel from '../components/panels/CursorGuardPanel.svelte';
  import QuickToolsPanel from '../components/panels/QuickToolsPanel.svelte';
  import { api, formatApiError } from '../lib/api';
  import { formatBytes } from '../lib/format';
  import { appStore } from '../lib/stores/app.svelte';
  import { taskStore } from '../lib/stores/tasks.svelte';
  import type {
    ExternalToolEntry,
    ManagedWindowInfo,
    WindowManagerSnapshot,
  } from '../lib/types';

  type TabId = 'filelock' | 'windows' | 'cursor' | 'utils' | 'external';
  let tab = $state<TabId>('filelock');
  let isSimple = $derived(appStore.settings.uiMode === 'simple');

  // File Locksmith (backed by taskStore so route/tab switches never interrupt active scan)
  let lockPath = $derived(taskStore.lockPath);
  let lockReport = $derived(taskStore.lockReport);
  let lockScanning = $derived(taskStore.lockScanning);

  // Window Manager
  let winSnap = $state<WindowManagerSnapshot | null>(null);
  let winLoading = $state(false);
  let winQuery = $state('');

  // External Green Tools
  let showAddForm = $state(false);
  let editId = $state('');
  let extName = $state('');
  let extCat = $state('常用工具');
  let extDesc = $state('');
  let extPath = $state('');
  let extArgs = $state('');
  let extWorkDir = $state('');
  let extAdmin = $state(false);
  let extQuery = $state('');

  let filteredWindows = $derived.by(() => {
    const list = winSnap?.windows ?? [];
    const q = winQuery.trim().toLowerCase();
    if (!q) return list;
    return list.filter(
      (w) =>
        w.title.toLowerCase().includes(q) ||
        w.processName.toLowerCase().includes(q) ||
        w.className.toLowerCase().includes(q),
    );
  });

  let filteredTools = $derived.by(() => {
    const list = appStore.externalTools;
    const q = extQuery.trim().toLowerCase();
    if (!q) return list;
    return list.filter(
      (t) =>
        t.name.toLowerCase().includes(q) ||
        t.category.toLowerCase().includes(q) ||
        t.description.toLowerCase().includes(q),
    );
  });

  function syncRequestedTab() {
    const req = appStore.consumeTabFor('toolbox');
    if (
      req === 'filelock' ||
      req === 'windows' ||
      req === 'cursor' ||
      req === 'utils' ||
      req === 'external'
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
    if (tab === 'windows' && !winSnap && !winLoading) void loadWindows();
    if (tab === 'external') void appStore.refreshExternalTools();
  });

  onMount(() => {
    syncRequestedTab();
    if (appStore.inTauri && tab === 'windows') void loadWindows();
  });

  async function pickLockTarget(folder: boolean) {
    try {
      const picked = await api.pickPathDialog({
        pickFolder: folder,
        title: folder ? '选择删不掉的文件夹' : '选择被占用的文件',
      });
      if (picked) {
        taskStore.lockPath = picked;
        await scanLocks();
      }
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    }
  }

  async function scanLocks() {
    await taskStore.scanFileLocks(taskStore.lockPath);
  }

  async function killLockPid(pid: number, processName: string) {
    appStore.busyLabel = `正在结束占用进程 ${processName}…`;
    try {
      const res = await api.executeAction('toolbox.file_lock.kill', { pid, processName });
      appStore.pushToast('ok', res.message);
      await Promise.all([scanLocks(), appStore.refreshElevation(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function loadWindows() {
    winLoading = true;
    try {
      winSnap = await api.listWindows();
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      winLoading = false;
    }
  }

  async function doWinOp(w: ManagedWindowInfo, payload: Record<string, unknown>) {
    try {
      const res = await api.executeAction('toolbox.window.control', {
        hwnd: w.hwnd,
        ...payload,
      });
      appStore.pushToast('info', res.message);
      await loadWindows();
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    }
  }

  function openNewToolForm() {
    editId = '';
    extName = '';
    extCat = '常用工具';
    extDesc = '';
    extPath = '';
    extArgs = '';
    extWorkDir = '';
    extAdmin = false;
    showAddForm = true;
  }

  function openEditToolForm(t: ExternalToolEntry) {
    editId = t.id;
    extName = t.name;
    extCat = t.category;
    extDesc = t.description;
    extPath = t.exePath;
    extArgs = t.args;
    extWorkDir = t.workingDir;
    extAdmin = t.runAsAdmin;
    showAddForm = true;
  }

  async function pickExtExe() {
    try {
      const picked = await api.pickPathDialog({
        pickFolder: false,
        title: '选择要收录的绿色工具 / 可执行程序',
        filterLabel: '可执行程序 (*.exe;*.bat;*.cmd;*.msc)',
        filterSpec: '*.exe;*.bat;*.cmd;*.msc',
      });
      if (picked) {
        extPath = picked;
        const meta = await api.inspectExeMeta(picked);
        if (!extName.trim()) extName = meta.suggestedName;
        if (!extDesc.trim()) extDesc = meta.description;
      }
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    }
  }

  async function saveExtTool() {
    try {
      const res = await api.executeAction('toolbox.ext_tool.save', {
        id: editId,
        name: extName,
        category: extCat,
        description: extDesc,
        exePath: extPath,
        args: extArgs,
        workingDir: extWorkDir,
        runAsAdmin: extAdmin,
      });
      appStore.pushToast('ok', res.message);
      showAddForm = false;
      await Promise.all([appStore.refreshExternalTools(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    }
  }

  async function removeExtTool(id: string) {
    try {
      const res = await api.executeAction('toolbox.ext_tool.delete', { id });
      appStore.pushToast('ok', res.message);
      await Promise.all([appStore.refreshExternalTools(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    }
  }

  const tabMeta: { id: TabId; label: string; simpleLabel: string; desc: string }[] = [
    {
      id: 'filelock',
      label: '文件占用解除',
      simpleLabel: '删不掉文件解锁',
      desc: '删除/移动文件提示“正在另一程序中打开”时，立刻找出占用进程并一键解除',
    },
    {
      id: 'windows',
      label: '窗口管理 (Win32)',
      simpleLabel: '窗口置顶与透明',
      desc: '让任意窗口置顶、半透明、居中改大小、无边框全屏、鼠标穿透或临时隐藏',
    },
    {
      id: 'cursor',
      label: '鼠标锁定抓凶与解锁',
      simpleLabel: '鼠标被框住解锁',
      desc: '监控并揪出把鼠标限制在小方框里的窗口/进程，支持一键解锁、全局紧急热键与潜伏窗口快查',
    },
    {
      id: 'utils',
      label: '取色 / 字体 / 剪贴板',
      simpleLabel: '取色与字体',
      desc: '跨多屏 11×11 物理像素放大镜取色 (HEX/RGB/HSL)、已装字体实时试打对比与剪贴板纯文本/清空',
    },
    {
      id: 'external',
      label: '外部绿色工具箱',
      simpleLabel: '我的便携工具',
      desc: '把本机已有的绿色软件（CPU-Z / Everything / HWiNFO 等）统一收录，支持 Ctrl+K 秒搜启动，零体积膨胀',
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
        {isSimple ? '实用小工具箱' : '实用工具箱（句柄 / 窗口 / 光标解锁 / 外部启动器）'}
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
            route: 'toolbox',
            tab: m.id,
            label: m.simpleLabel,
            desc: m.desc,
          });
        }}
        class="flex items-center gap-1 rounded-lg border border-border bg-surface px-2.5 py-1.5 text-[12px] text-ink-muted hover:text-ink cursor-pointer"
      >
        <Star
          size={13}
          class={appStore.isFavorite('toolbox', tab) ? 'text-warn' : ''}
          fill={appStore.isFavorite('toolbox', tab) ? 'currentColor' : 'none'}
        />
        <span>{appStore.isFavorite('toolbox', tab) ? '已收藏' : '收藏'}</span>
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
        class="flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-[12.5px] font-medium transition-colors cursor-pointer {tab === item.id
          ? 'bg-accent text-white shadow-xs'
          : 'text-ink-muted hover:bg-surface hover:text-ink'}"
      >
        {#if item.id === 'filelock'}
          <FileKey2 size={14} />
        {:else if item.id === 'windows'}
          <AppWindow size={14} />
        {:else if item.id === 'cursor'}
          <Crosshair size={14} />
        {:else if item.id === 'utils'}
          <Pipette size={14} />
        {:else}
          <Box size={14} />
        {/if}
        <span>{isSimple ? item.simpleLabel : item.label}</span>
      </button>
    {/each}
  </div>
  {/if}

  <!-- TAB 1: File Locksmith -->
  {#if tab === 'filelock'}
    <div class="rounded-xl border border-border bg-panel p-4 space-y-4">
      <div class="flex flex-wrap items-center gap-2">
        <input
          bind:value={taskStore.lockPath}
          onkeydown={(e) => e.key === 'Enter' && void scanLocks()}
          type="text"
          placeholder="粘贴文件路径，或点击右侧按钮选择文件 / 文件夹…"
          class="min-w-[240px] flex-1 rounded-lg border border-border bg-surface px-3 py-2 text-[13px] font-mono text-ink outline-none focus:border-accent"
        />
        <button
          type="button"
          onclick={() => void pickLockTarget(false)}
          class="rounded-lg border border-border bg-surface px-3 py-2 text-[12.5px] text-ink hover:border-border-strong cursor-pointer"
        >
          选文件
        </button>
        <button
          type="button"
          onclick={() => void pickLockTarget(true)}
          class="rounded-lg border border-border bg-surface px-3 py-2 text-[12.5px] text-ink hover:border-border-strong cursor-pointer"
        >
          选文件夹
        </button>
        <button
          type="button"
          onclick={scanLocks}
          disabled={lockScanning || !lockPath.trim()}
          class="flex items-center gap-1.5 rounded-lg bg-accent px-4 py-2 text-[12.5px] font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
        >
          <Search size={14} />
          <span>{lockScanning ? '扫描中…' : '查谁在占用'}</span>
        </button>
      </div>

      {#if lockReport}
        <div class="rounded-lg border border-border bg-surface/50 px-3.5 py-2 text-[12px] text-ink-muted">
          目标：<code class="font-mono text-ink">{lockReport.targetPath}</code> · 已检查 {lockReport.scannedFiles} 个文件 · 找到
          <strong class={lockReport.holders.length > 0 ? 'text-warn' : 'text-ok'}>
            {lockReport.holders.length}
          </strong>
          个占用进程
        </div>

        {#if lockReport.note}
          <div class="rounded-lg border border-border bg-surface px-3.5 py-2.5 text-[12px] text-ink-subtle">
            {lockReport.note}
          </div>
        {/if}

        {#if lockReport.holders.length > 0}
          <div class="divide-y divide-border overflow-hidden rounded-lg border border-border">
            {#each lockReport.holders as h (h.pid)}
              <div class="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
                <div class="min-w-0 flex-1 space-y-0.5">
                  <div class="flex flex-wrap items-center gap-2">
                    <span class="text-[13.5px] font-semibold text-ink">{h.appName}</span>
                    <span class="rounded bg-surface px-1.5 py-0.5 text-[11px] text-ink-subtle ring-1 ring-border">
                      {h.appType}
                    </span>
                    {#if h.isProtected}
                      <span class="rounded bg-danger/10 px-1.5 py-0.5 text-[10.5px] text-danger">关键系统进程（禁止强杀）</span>
                    {/if}
                  </div>
                  <div class="flex flex-wrap gap-3 text-[11.5px] text-ink-subtle">
                    <span>进程：{h.processName}</span>
                    {#if !isSimple}
                      <code class="font-mono">PID {h.pid}</code>
                      {#if h.serviceName}<span>服务：{h.serviceName}</span>{/if}
                    {/if}
                    {#if h.workingSetBytes > 0}<span>内存：{formatBytes(h.workingSetBytes)}</span>{/if}
                  </div>
                  {#if !isSimple && h.exePath}
                    <div class="truncate font-mono text-[11px] text-ink-subtle">{h.exePath}</div>
                  {/if}
                </div>
                <div class="flex items-center gap-2">
                  {#if h.exePath}
                    <button
                      type="button"
                      onclick={() => void api.revealInExplorer(h.exePath!)}
                      class="rounded-md border border-border bg-surface px-2.5 py-1 text-[12px] text-ink-muted hover:text-ink cursor-pointer"
                    >
                      定位
                    </button>
                  {/if}
                  {#if !h.isProtected}
                    <button
                      type="button"
                      onclick={() => void killLockPid(h.pid, h.processName)}
                      class="flex items-center gap-1 rounded-md bg-danger px-3 py-1 text-[12px] font-medium text-white hover:opacity-90 cursor-pointer"
                    >
                      <Unlock size={12.5} />
                      <span>结束解锁</span>
                    </button>
                  {/if}
                </div>
              </div>
            {/each}
          </div>
        {/if}
      {:else}
        <div class="rounded-lg border border-dashed border-border py-12 text-center text-[13px] text-ink-subtle">
          基于 Windows 原生 Restart Manager API 实现，纯本机零外部驱动。遇到 U 盘退不出或文件删不掉时选一下即可秒查。
        </div>
      {/if}
    </div>

  <!-- TAB 2: Window Manager -->
  {:else if tab === 'windows'}
    <div class="rounded-xl border border-border bg-panel p-4 space-y-3">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h3 class="text-[14px] font-semibold text-ink">
            当前桌面窗口（{winSnap?.windows.length ?? 0} 个）
            {#if winSnap && winSnap.hiddenByUsCount > 0}
              <span class="ml-1.5 rounded-full bg-warn/15 px-2 py-0.5 text-[11px] text-warn">
                已临时隐藏 {winSnap.hiddenByUsCount} 个
              </span>
            {/if}
          </h3>
          <p class="text-[12px] text-ink-subtle">
            适合一边看视频/查资料一边写代码（置顶 + 半透明），或把窗口一键隐藏/恢复。
          </p>
        </div>
        <div class="flex items-center gap-2">
          <input
            bind:value={winQuery}
            type="text"
            placeholder="搜索窗口标题或进程…"
            class="w-48 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12.5px] text-ink outline-none focus:border-accent"
          />
          <button
            type="button"
            onclick={loadWindows}
            disabled={winLoading}
            class="flex items-center gap-1 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12px] text-ink-muted hover:text-ink cursor-pointer"
          >
            <RefreshCw size={13} class={winLoading ? 'animate-spin' : ''} />
            <span>刷新</span>
          </button>
        </div>
      </div>

      <div class="space-y-2">
        {#each filteredWindows as w (w.hwnd)}
          <div class="rounded-lg border {w.hiddenByUs ? 'border-warn/50 bg-warn/5' : w.topmost ? 'border-accent/40 bg-accent-soft/30' : 'border-border bg-surface/40'} p-3 space-y-2.5">
            <div class="flex flex-wrap items-start justify-between gap-2">
              <div class="min-w-0 flex-1">
                <div class="flex flex-wrap items-center gap-1.5">
                  <span class="truncate text-[13px] font-semibold text-ink">{w.title}</span>
                  {#if w.topmost}
                    <span class="rounded bg-accent-soft px-1.5 py-0.5 text-[10px] font-medium text-accent">已置顶</span>
                  {/if}
                  {#if w.hiddenByUs}
                    <span class="rounded bg-warn/15 px-1.5 py-0.5 text-[10px] font-medium text-warn">已隐藏</span>
                  {/if}
                  {#if w.borderless}
                    <span class="rounded bg-ok/15 px-1.5 py-0.5 text-[10px] font-medium text-ok">无边框全屏</span>
                  {/if}
                  {#if w.clickThrough}
                    <span class="rounded bg-danger/15 px-1.5 py-0.5 text-[10px] font-medium text-danger">鼠标穿透中</span>
                  {/if}
                </div>
                <div class="text-[11px] text-ink-subtle">
                  {w.processName} · {w.width}×{w.height}
                  {#if !isSimple}
                    · <code class="font-mono">PID {w.pid} · HWND 0x{w.hwnd.toString(16)} · {w.className}</code>
                  {/if}
                </div>
              </div>
              <div class="flex flex-wrap items-center gap-1.5">
                <button
                  type="button"
                  onclick={() => void doWinOp(w, { op: 'topmost', enabled: !w.topmost })}
                  class="flex items-center gap-1 rounded-md border px-2 py-1 text-[11.5px] cursor-pointer {w.topmost
                    ? 'border-accent bg-accent text-white'
                    : 'border-border bg-panel text-ink-muted hover:text-ink'}"
                >
                  {#if w.topmost}<PinOff size={12} />{:else}<Pin size={12} />{/if}
                  <span>{w.topmost ? '取消置顶' : '置顶'}</span>
                </button>
                <button
                  type="button"
                  onclick={() => void doWinOp(w, { op: 'center' })}
                  class="rounded-md border border-border bg-panel px-2 py-1 text-[11.5px] text-ink-muted hover:text-ink cursor-pointer"
                >
                  居中
                </button>
                <button
                  type="button"
                  onclick={() => void doWinOp(w, { op: 'borderless', enabled: !w.borderless })}
                  class="flex items-center gap-1 rounded-md border px-2 py-1 text-[11.5px] cursor-pointer {w.borderless
                    ? 'border-ok bg-ok text-white'
                    : 'border-border bg-panel text-ink-muted hover:text-ink'}"
                >
                  {#if w.borderless}<Minimize2 size={12} />{:else}<Maximize2 size={12} />{/if}
                  <span>{w.borderless ? '恢复边框' : '无边框'}</span>
                </button>
                {#if !isSimple || w.clickThrough}
                  <button
                    type="button"
                    onclick={() => void doWinOp(w, { op: 'click_through', enabled: !w.clickThrough })}
                    class="flex items-center gap-1 rounded-md border px-2 py-1 text-[11.5px] cursor-pointer {w.clickThrough
                      ? 'border-danger bg-danger text-white'
                      : 'border-border bg-panel text-ink-muted hover:text-ink'}"
                    title="开启后鼠标点击会直接穿透该窗口，随时可点此关闭恢复"
                  >
                    <MousePointerClick size={12} />
                    <span>{w.clickThrough ? '关闭穿透' : '鼠标穿透'}</span>
                  </button>
                {/if}
                <button
                  type="button"
                  onclick={() => void doWinOp(w, { op: w.hiddenByUs ? 'show' : 'hide' })}
                  class="flex items-center gap-1 rounded-md border px-2 py-1 text-[11.5px] cursor-pointer {w.hiddenByUs
                    ? 'border-warn bg-warn text-white'
                    : 'border-border bg-panel text-ink-muted hover:text-ink'}"
                >
                  {#if w.hiddenByUs}<Eye size={12} />{:else}<EyeOff size={12} />{/if}
                  <span>{w.hiddenByUs ? '恢复显示' : '隐藏'}</span>
                </button>
              </div>
            </div>

            <div class="flex flex-wrap items-center justify-between gap-3 border-t border-border/60 pt-2 text-[11.5px]">
              <label class="flex items-center gap-2 text-ink-subtle">
                <span>不透明度</span>
                <input
                  type="range"
                  min="25"
                  max="100"
                  step="5"
                  value={w.opacityPct}
                  onchange={(e) =>
                    void doWinOp(w, {
                      op: 'opacity',
                      opacityPct: Number(e.currentTarget.value),
                    })}
                  class="w-32 accent-accent"
                />
                <span class="w-9 font-mono text-ink">{w.opacityPct}%</span>
              </label>
              {#if !isSimple}
                <div class="flex items-center gap-1">
                  <span class="text-ink-subtle">快捷尺寸：</span>
                  {#each [[1280, 720], [1600, 900], [1920, 1080]] as [rw, rh]}
                    <button
                      type="button"
                      onclick={() => void doWinOp(w, { op: 'resize', width: rw, height: rh })}
                      class="rounded border border-border bg-panel px-1.5 py-0.5 font-mono text-[10.5px] text-ink-muted hover:text-ink cursor-pointer"
                    >
                      {rw}×{rh}
                    </button>
                  {/each}
                </div>
              {/if}
            </div>
          </div>
        {/each}
      </div>
    </div>

  <!-- TAB 3: Cursor Clip Guard & Unlocker -->
  {:else if tab === 'cursor'}
    <CursorGuardPanel {isSimple} />

  <!-- TAB 4: On-Demand Quick Tools (Color Picker / System Fonts / Clipboard) -->
  {:else if tab === 'utils'}
    <QuickToolsPanel {isSimple} />

  <!-- TAB 5: External Green Tools Launcher -->
  {:else}
    <div class="rounded-xl border border-border bg-panel p-4 space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h3 class="text-[14px] font-semibold text-ink">
            我的外部绿色工具箱（{appStore.externalTools.length} 款）
          </h3>
          <p class="text-[12px] text-ink-subtle">
            不把上百 MB 工具打进安装包，只记录你电脑上已有绿色软件的路径，自动读取软件名与说明，按 <kbd class="font-mono">Ctrl+K</kbd> 随时秒搜启动。
          </p>
        </div>
        <div class="flex items-center gap-2">
          <input
            bind:value={extQuery}
            type="text"
            placeholder="筛选工具…"
            class="w-40 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12.5px] text-ink outline-none focus:border-accent"
          />
          <button
            type="button"
            onclick={openNewToolForm}
            class="flex items-center gap-1.5 rounded-lg bg-accent px-3.5 py-1.5 text-[12.5px] font-medium text-white hover:opacity-90 cursor-pointer"
          >
            <Plus size={14} />
            <span>添加工具</span>
          </button>
        </div>
      </div>

      {#if showAddForm}
        <div class="rounded-xl border border-accent/40 bg-surface/70 p-4 space-y-3">
          <div class="text-[13.5px] font-semibold text-ink">
            {editId ? '编辑外部工具' : '收录新的绿色工具'}
          </div>
          <div class="flex gap-2">
            <input
              bind:value={extPath}
              type="text"
              placeholder="程序路径（如 D:\Tools\CPU-Z\cpuz_x64.exe）"
              class="flex-1 rounded-lg border border-border bg-panel px-3 py-1.5 font-mono text-[12.5px] text-ink outline-none focus:border-accent"
            />
            <button
              type="button"
              onclick={pickExtExe}
              class="flex items-center gap-1 rounded-lg border border-border bg-panel px-3 py-1.5 text-[12.5px] text-ink hover:border-accent cursor-pointer"
            >
              <FolderOpen size={13.5} /> 选择 exe
            </button>
          </div>
          <div class="grid gap-2.5 sm:grid-cols-2">
            <input
              bind:value={extName}
              type="text"
              placeholder="显示名称（选 exe 后自动识别）"
              class="rounded-lg border border-border bg-panel px-3 py-1.5 text-[12.5px] text-ink outline-none focus:border-accent"
            />
            <input
              bind:value={extCat}
              type="text"
              placeholder="分类（如 硬件检测 / 磁盘工具 / 常用工具）"
              class="rounded-lg border border-border bg-panel px-3 py-1.5 text-[12.5px] text-ink outline-none focus:border-accent"
            />
          </div>
          <input
            bind:value={extDesc}
            type="text"
            placeholder="一句话说明（这个工具干嘛用的）"
            class="w-full rounded-lg border border-border bg-panel px-3 py-1.5 text-[12.5px] text-ink outline-none focus:border-accent"
          />
          {#if !isSimple}
            <div class="grid gap-2.5 sm:grid-cols-2">
              <input
                bind:value={extArgs}
                type="text"
                placeholder="可选启动参数"
                class="rounded-lg border border-border bg-panel px-3 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent"
              />
              <input
                bind:value={extWorkDir}
                type="text"
                placeholder="可选工作目录（留空则默认程序所在目录）"
                class="rounded-lg border border-border bg-panel px-3 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent"
              />
            </div>
          {/if}
          <div class="flex flex-wrap items-center justify-between gap-2 pt-1">
            <label class="flex items-center gap-2 text-[12.5px] text-ink-muted cursor-pointer">
              <input type="checkbox" bind:checked={extAdmin} class="h-4 w-4 accent-accent" />
              <span>默认以管理员身份启动</span>
            </label>
            <div class="flex items-center gap-2">
              <button
                type="button"
                onclick={() => (showAddForm = false)}
                class="rounded-lg border border-border bg-panel px-3 py-1.5 text-[12px] text-ink-muted cursor-pointer"
              >
                取消
              </button>
              <button
                type="button"
                onclick={saveExtTool}
                disabled={!extName.trim() || !extPath.trim()}
                class="rounded-lg bg-accent px-3.5 py-1.5 text-[12px] font-medium text-white disabled:opacity-50 cursor-pointer"
              >
                保存收录
              </button>
            </div>
          </div>
        </div>
      {/if}

      {#if filteredTools.length === 0}
        <div class="rounded-lg border border-dashed border-border py-12 text-center space-y-2">
          <div class="text-[13px] text-ink-subtle">还没有收录任何外部绿色工具</div>
          <div class="text-[12px] text-ink-subtle">
            可以把 CPU-Z、CrystalDiskInfo、Everything、HWiNFO、SpaceSniffer 等常用便携软件加进来统一管理。
          </div>
        </div>
      {:else}
        <div class="grid gap-3 md:grid-cols-2">
          {#each filteredTools as t (t.id)}
            <div class="flex flex-col justify-between gap-3 rounded-xl border border-border bg-surface/50 p-3.5">
              <div class="space-y-1">
                <div class="flex items-center justify-between gap-2">
                  <div class="flex items-center gap-2 min-w-0">
                    <span class="truncate text-[13.5px] font-semibold text-ink">{t.name}</span>
                    <span class="shrink-0 rounded-full bg-panel px-2 py-0.5 text-[10.5px] text-ink-subtle ring-1 ring-border">
                      {t.category}
                    </span>
                  </div>
                  {#if !t.exists}
                    <span class="shrink-0 rounded bg-danger/15 px-1.5 py-0.5 text-[10px] text-danger">路径失效</span>
                  {/if}
                </div>
                <p class="text-[12px] text-ink-subtle">{t.description}</p>
                {#if !isSimple}
                  <div class="truncate font-mono text-[11px] text-ink-subtle">{t.exePath}</div>
                {/if}
              </div>
              <div class="flex items-center justify-between border-t border-border/70 pt-2">
                <div class="flex items-center gap-1.5">
                  <button
                    type="button"
                    onclick={() => void appStore.togglePinExternalTool(t)}
                    title={appStore.isExternalToolPinned(t.id)
                      ? '从「总览与场景」移除该工具卡片'
                      : '作为自定义组件卡片固定到「总览与场景」首页'}
                    class="inline-flex items-center gap-1 rounded px-2 py-1 text-[11.5px] cursor-pointer {appStore.isExternalToolPinned(t.id)
                      ? 'bg-accent-soft text-accent font-medium'
                      : 'text-ink-muted hover:bg-panel hover:text-ink'}"
                  >
                    {#if appStore.isExternalToolPinned(t.id)}
                      <PinOff size={11.5} />
                      <span>已在首页</span>
                    {:else}
                      <Pin size={11.5} />
                      <span>上首页</span>
                    {/if}
                  </button>
                  <button
                    type="button"
                    onclick={() => openEditToolForm(t)}
                    class="rounded px-2 py-1 text-[11.5px] text-ink-muted hover:bg-panel hover:text-ink cursor-pointer"
                  >
                    编辑
                  </button>
                  <button
                    type="button"
                    onclick={() => void api.revealInExplorer(t.exePath)}
                    class="rounded px-2 py-1 text-[11.5px] text-ink-muted hover:bg-panel hover:text-ink cursor-pointer"
                  >
                    目录
                  </button>
                  <button
                    type="button"
                    onclick={() => void removeExtTool(t.id)}
                    class="rounded p-1 text-ink-subtle hover:bg-danger/10 hover:text-danger cursor-pointer"
                    title="移除卡片（不删原文件）"
                  >
                    <Trash2 size={12.5} />
                  </button>
                </div>
                <div class="flex items-center gap-1.5">
                  {#if !t.runAsAdmin}
                    <button
                      type="button"
                      onclick={() => void appStore.launchExternalTool(t.id, true)}
                      disabled={!t.exists}
                      title="以管理员身份运行"
                      class="rounded-md border border-border bg-panel p-1.5 text-ink-muted hover:text-warn disabled:opacity-40 cursor-pointer"
                    >
                      <Shield size={12.5} />
                    </button>
                  {/if}
                  <button
                    type="button"
                    onclick={() => void appStore.launchExternalTool(t.id)}
                    disabled={!t.exists}
                    class="flex items-center gap-1 rounded-md bg-accent px-3 py-1 text-[12px] font-medium text-white hover:opacity-90 disabled:opacity-40 cursor-pointer"
                  >
                    <Play size={12} />
                    <span>{t.runAsAdmin ? '管理员启动' : '启动'}</span>
                  </button>
                </div>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
</div>
