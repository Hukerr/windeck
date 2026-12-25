<script lang="ts">
  import { untrack } from 'svelte';
  import {
    AlertTriangle,
    ArrowDown,
    ArrowUp,
    FolderOpen,
    HardDrive,
    Keyboard,
    MousePointer2,
    Palette,
    Plus,
    Power,
    RefreshCw,
    RotateCcw,
    Save,
    Sparkles,
    Terminal,
    Trash2,
    Wrench,
  } from 'lucide-svelte';
  import ModeToggle from '../components/ModeToggle.svelte';
  import ContextMenuPanel from '../components/panels/ContextMenuPanel.svelte';
  import InputMethodPanel from '../components/panels/InputMethodPanel.svelte';
  import SystemRepairPanel from '../components/panels/SystemRepairPanel.svelte';
  import TweaksExtraPanels from '../components/panels/TweaksExtraPanels.svelte';
  import { api, formatApiError } from '../lib/api';
  import { formatBytes } from '../lib/format';
  import { appStore } from '../lib/stores/app.svelte';
  import type { StorageItem, TweaksSnapshot, WslConfigData } from '../lib/types';

  let twData = $state<TweaksSnapshot | null>(null);
  let loading = $state(false);
  let activeTab = $state<'appearance' | 'repair' | 'context' | 'ime' | 'storage' | 'wsl' | 'path'>('appearance');
  let isSimple = $derived(appStore.settings.uiMode === 'simple');

  $effect(() => {
    void appStore.tabRequestNonce;
    const req = appStore.consumeTabFor('system');
    if (req === 'context' || req === 'ime') activeTab = req;
    else if (req === 'repair') activeTab = 'repair';
    else if (req === 'env' || req === 'path') activeTab = 'path';
    else if (req === 'appearance' || req === 'storage' || req === 'wsl') activeTab = req;
  });

  // Cleanup confirm
  let confirmCleanId = $state<string | null>(null);

  // PATH editor draft
  let pathScope = $state<'user' | 'system'>('user');
  let pathLines = $state<string[]>([]);
  let newPathInput = $state('');

  // WSL config draft
  let wslDraft = $state<WslConfigData | null>(null);
  let wslRaw = $state('');

  const appearanceItems: {
    key: string;
    title: string;
    desc: string;
    badge?: string;
    field: keyof TweaksSnapshot['appearance'];
    autoRestartExplorer?: boolean;
    expertOnly?: boolean;
  }[] = [
    {
      key: 'classicContextMenu',
      title: '恢复 Win10 经典完整右键菜单',
      desc: '右键文件/空白处直接展开全部选项，兼容 Win11 21H2–26H2 (Build 26300+) 双右键引擎，切换后自动安全刷新桌面立刻生效。',
      badge: '热门 · 兼容 26H2',
      field: 'classicContextMenu',
      autoRestartExplorer: true,
    },
    {
      key: 'classicTerminalMenu',
      title: '右键固定显示「在终端中打开 (Windows Terminal)」',
      desc: '在文件夹、空白处与磁盘右键固定写入 Windows 终端入口，防止 Win11 更新或切回经典菜单后找不到终端（纯当前用户写入，随时可关闭）。',
      badge: '实用',
      field: 'classicTerminalMenu',
    },
    {
      key: 'showFileExtensions',
      title: '显示文件后缀名（如 .exe / .jpg）',
      desc: '一眼看清文件真实格式，既方便改后缀也能防止点到伪装成文档的病毒程序，切换后立即同步刷新已打开窗口。',
      badge: '推荐',
      field: 'showFileExtensions',
    },
    {
      key: 'showHiddenFiles',
      title: '显示隐藏的文件和文件夹',
      desc: '方便查找 AppData、.git 等系统默认隐藏的配置目录，切换后立即同步刷新已打开窗口。',
      field: 'showHiddenFiles',
    },
    {
      key: 'taskbarAlignLeft',
      title: '任务栏图标靠左对齐',
      desc: '关闭后保持 Win11 默认居中，开启后回到经典的左下角开始菜单位置。',
      field: 'taskbarAlignLeft',
    },
    {
      key: 'taskbarEndTask',
      title: '任务栏右键直接「结束任务」',
      desc: '软件卡死时直接右键任务栏图标就能强关，不用再打开任务管理器。',
      badge: '实用',
      field: 'taskbarEndTask',
    },
    {
      key: 'explorerLaunchToPc',
      title: '打开文件夹默认进入「此电脑」',
      desc: 'Win+E 打开资源管理器直接看 C/D 盘，而不是默认的「主页」推荐列表。',
      badge: '推荐',
      field: 'explorerLaunchToPc',
    },
    {
      key: 'explorerFullPath',
      title: '文件夹标题栏显示完整路径',
      desc: '在资源管理器顶部直接看到当前所在的完整磁盘路径，避免多层同名目录搞混。',
      field: 'explorerFullPath',
    },
    {
      key: 'gameModeEnabled',
      title: 'Windows 游戏模式 (Game Mode)',
      desc: '玩游戏时自动减少后台 Windows 更新与驱动推送打扰，保持帧率更稳。',
      field: 'gameModeEnabled',
    },
    {
      key: 'appLightTheme',
      title: 'Windows 应用使用浅色主题',
      desc: '单独控制文件资源管理器、设置等窗口的浅色/深色外观。',
      field: 'appLightTheme',
      expertOnly: true,
    },
    {
      key: 'systemLightTheme',
      title: 'Windows 任务栏使用浅色主题',
      desc: '单独控制任务栏和开始菜单的浅色/深色外观。',
      field: 'systemLightTheme',
      expertOnly: true,
    },
  ];

  const modern26h2MenuItems: {
    key: string;
    title: string;
    desc: string;
    field: keyof TweaksSnapshot['appearance'];
  }[] = [
    {
      key: 'modernMenuDemoteTopBar',
      title: '顶部剪切/复制/删除图标栏改为常规文字列表',
      desc: '取消 Win11 顶部那排容易点错的小图标栏，让复制、粘贴、重命名、删除回到熟悉的文字行。',
      field: 'modernMenuDemoteTopBar',
    },
    {
      key: 'modernMenuMoveProperties',
      title: '将「属性」固定在菜单最底部',
      desc: '还原经典的底部「属性」位置，右键完顺手直达底部不用四处找。',
      field: 'modernMenuMoveProperties',
    },
    {
      key: 'modernMenuShowMore',
      title: '保留「显示更多选项」入口',
      desc: '在新版菜单底部始终保留传统扩展二级菜单入口，方便调出旧软件插件。',
      field: 'modernMenuShowMore',
    },
    {
      key: 'modernMenuShowSendTo',
      title: '一级菜单直接显示「发送到 (SendTo)」',
      desc: '无需展开更多选项，直接在一级右键菜单里使用「发送到桌面快捷方式」等目标。',
      field: 'modernMenuShowSendto',
    },
  ];

  async function refresh(force = false) {
    if (!appStore.inTauri) return;
    loading = true;
    try {
      const snap = await api.getTweaksSnapshot(force);
      twData = snap;
      pathLines = (pathScope === 'user' ? snap.userPath : snap.systemPath).map((e) => e.raw);
      wslDraft = { ...snap.wsl.config };
      wslRaw = snap.wsl.config.rawContent;
      confirmCleanId = null;
    } catch (err) {
      appStore.pushToast('error', `读取系统偏好失败：${formatApiError(err)}`);
    } finally {
      loading = false;
    }
  }

  function switchPathScope(scope: 'user' | 'system') {
    pathScope = scope;
    if (twData) {
      pathLines = (scope === 'user' ? twData.userPath : twData.systemPath).map((e) => e.raw);
    }
  }

  async function toggleAppearance(key: string, enabled: boolean, restartExplorer = false) {
    if (restartExplorer) {
      appStore.busyLabel = '正在应用右键菜单设置并安全刷新桌面…';
    }
    try {
      const res = await api.executeAction('tweaks.appearance.set', {
        key,
        enabled,
        restartExplorer,
      });
      await refresh(true);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      if (restartExplorer) {
        appStore.busyLabel = null;
      }
    }
  }

  async function restartExplorer() {
    appStore.busyLabel = '正在重启桌面与资源管理器…';
    try {
      const res = await api.executeAction('tweaks.explorer.restart', {});
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function cleanStorage(item: StorageItem) {
    confirmCleanId = null;
    appStore.busyLabel = `正在清理「${item.label}」…`;
    try {
      const res = await api.executeAction('tweaks.storage.clean', { target: item.id });
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  function addPathLine() {
    const clean = newPathInput.trim().replace(/^"+|"+$/g, '');
    if (!clean) return;
    pathLines = [...pathLines, clean];
    newPathInput = '';
  }

  function dedupePathLines() {
    const seen = new Set<string>();
    const out: string[] = [];
    for (const line of pathLines) {
      const trimmed = line.trim();
      const ref = currentRefMap.get(line) ?? currentRefMap.get(trimmed);
      const basis = (ref?.expanded || trimmed).replace(/\//g, '\\').replace(/\\+$/, '').toLowerCase();
      if (basis && !seen.has(basis)) {
        seen.add(basis);
        out.push(trimmed);
      }
    }
    const removed = pathLines.length - out.length;
    pathLines = out;
    appStore.pushToast('info', removed > 0 ? `已移除 ${removed} 条重复路径（记得点「保存 PATH」）` : '没有检测到重复路径');
  }

  function removeBrokenPathLines() {
    if (!twData) return;
    const refList = pathScope === 'user' ? twData.userPath : twData.systemPath;
    const brokenSet = new Set(refList.filter((e) => !e.exists).map((e) => e.raw));
    const isProtectedSysEntry = (raw: string) => {
      if (pathScope !== 'system') return false;
      const n = raw.trim().replace(/\//g, '\\').replace(/\\+$/, '').toLowerCase();
      return n === '%systemroot%\\system32' || n === '%systemroot%' || n === '%windir%\\system32';
    };
    const before = pathLines.length;
    pathLines = pathLines.filter((l) => !brokenSet.has(l) || isProtectedSysEntry(l));
    const removed = before - pathLines.length;
    appStore.pushToast('info', removed > 0 ? `已移除 ${removed} 条无效路径（记得点「保存 PATH」）` : '没有失效路径');
  }

  function movePath(idx: number, delta: number) {
    const nextIdx = idx + delta;
    if (nextIdx < 0 || nextIdx >= pathLines.length) return;
    const copy = [...pathLines];
    const [item] = copy.splice(idx, 1);
    copy.splice(nextIdx, 0, item);
    pathLines = copy;
  }

  async function savePath() {
    appStore.busyLabel = `正在保存${pathScope === 'system' ? '系统' : '用户'} PATH…`;
    try {
      const res = await api.executeAction('tweaks.path.set', {
        scope: pathScope,
        entries: pathLines,
      });
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', `${res.message}（可一键撤销）`);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function shutdownWsl() {
    appStore.busyLabel = '正在关闭全部 WSL2 Linux 子系统并释放内存…';
    try {
      const res = await api.executeAction('tweaks.wsl.shutdown', {});
      await refresh();
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function togglePerfTweak(key: 'hagsEnabled' | 'mpoDisabled', enabled: boolean) {
    appStore.busyLabel = '正在应用显卡与游戏底层设置（需管理员）…';
    try {
      const res = await api.executeAction('tweaks.perf.set', { key, enabled });
      await Promise.all([refresh(), appStore.refreshElevation(), appStore.refreshAudits()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function saveWslConfig(useRaw: boolean) {
    if (!wslDraft) return;
    appStore.busyLabel = '正在保存 .wslconfig…';
    try {
      const payload = useRaw ? { rawContent: wslRaw } : { config: wslDraft };
      const res = await api.executeAction('tweaks.wsl.config.save', payload);
      await refresh();
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  function applyWslPreset(mem: string, procs: string, reclaim: string) {
    if (!wslDraft) return;
    wslDraft = { ...wslDraft, memory: mem, processors: procs, autoMemoryReclaim: reclaim };
  }

  let currentRefMap = $derived.by(() => {
    const map = new Map<string, { exists: boolean; isDuplicate: boolean; expanded: string }>();
    if (!twData) return map;
    const src = pathScope === 'user' ? twData.userPath : twData.systemPath;
    for (const e of src) {
      map.set(e.raw, { exists: e.exists, isDuplicate: e.isDuplicate, expanded: e.expanded });
    }
    return map;
  });

  let cleanableTotal = $derived(
    twData
      ? twData.storage.filter((s) => s.canClean).reduce((acc, s) => acc + s.sizeBytes, 0)
      : 0,
  );

  $effect(() => {
    if (!['ime', 'repair', 'context'].includes(activeTab) && !twData) {
      untrack(() => {
        if (!loading) void refresh();
      });
    }
  });
</script>

<div class="mx-auto {isSimple ? 'max-w-5xl space-y-4' : 'max-w-6xl space-y-5'}">
  <!-- Header -->
  {#if !appStore.isFocusedDetail || (activeTab !== 'repair' && activeTab !== 'context' && activeTab !== 'ime')}
    <section class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-panel px-5 py-3.5">
      <div class="space-y-0.5">
        {#if appStore.isFocusedDetail}
          <h2 class="text-[14.5px] font-semibold text-ink">
            {#if activeTab === 'appearance'}Win11 顺手设置与外观
            {:else if activeTab === 'storage'}系统临时文件与快捷存储清理（{formatBytes(cleanableTotal)} 可清理）
            {:else if activeTab === 'wsl'}WSL2 内存回收与配置
            {:else}环境变量与 PATH 管理{/if}
          </h2>
          <p class="text-[12px] text-ink-subtle">
            {#if activeTab === 'appearance'}
              所有系统外观与交互修改均自动记录备份快照，不顺手随时一键撤销。
            {:else if activeTab === 'storage'}
              只清理临时目录、系统更新缓存与回收站，绝不误删个人文档。
            {:else if activeTab === 'wsl'}
              查看运行中的 WSL2 发行版、一键释放内存并编辑 <code class="font-mono">.wslconfig</code>。
            {:else}
              可视化编辑用户 / 系统 PATH 与全量环境变量，自动去重并标红无效路径。
            {/if}
          </p>
        {:else if isSimple}
          <h2 class="text-[16px] font-semibold text-ink">
            系统偏好、垃圾清理与 WSL2 内存释放
          </h2>
          <p class="text-[12.5px] text-ink-subtle">
            一键找回 Win10 经典右键菜单、切换深浅色、清理临时缓存文件；如果你平时用 WSL2 写代码，还能一键回收它占用的内存。
          </p>
        {:else}
          <h2 class="text-[15.5px] font-semibold text-ink">系统偏好与 WSL2 · 专业模式（外观 / 清理 / .wslconfig / PATH）</h2>
          <p class="text-[12px] text-ink-subtle">
            可视化管理 User/System PATH 环境变量（去重/标红失效路径）、Win11 注册表外观项、缓存目录与 <code class="font-mono">.wslconfig</code> 原文。
          </p>
        {/if}
      </div>
      <div class="flex flex-wrap items-center gap-2">
        {#if !appStore.isFocusedDetail}
          <ModeToggle />
        {/if}
        <button type="button" onclick={() => { api.invalidateCache('tweaks:'); void refresh(); }} disabled={loading || !appStore.inTauri} class="flex items-center gap-1.5 rounded-lg border border-border bg-panel-alt px-2.5 py-1.5 text-[12px] font-medium text-ink-muted hover:text-ink cursor-pointer">
          <RefreshCw size={13.5} class={loading ? 'animate-spin' : ''} /><span>刷新</span>
        </button>
      </div>
    </section>
  {/if}

  <!-- Sub-tabs (hidden in focused Hub drill-down mode) -->
  {#if !appStore.isFocusedDetail}
  <section class="flex flex-wrap gap-2">
    {#each [
      { id: 'appearance', label: isSimple ? 'Win11 顺手设置' : '外观与游戏微调', icon: 'pal' },
      { id: 'ime', label: '输入法与键盘修复', icon: 'ime' },
      { id: 'repair', label: isSimple ? '系统一键修复' : '系统修复 (SFC/DISM)', icon: 'rep' },
      { id: 'context', label: isSimple ? '右键菜单管理' : '完整右键 / SendTo / WinX', icon: 'ctx' },
      { id: 'storage', label: `快速缓存 (${formatBytes(cleanableTotal)})`, icon: 'hd' },
      { id: 'wsl', label: 'WSL2 内存与配置', icon: 'term' },
      { id: 'path', label: isSimple ? '环境变量与 PATH' : '全量环境变量 & PATH', icon: 'folder' },
    ] as tab}
      <button
        type="button"
        onclick={() => (activeTab = tab.id as typeof activeTab)}
        class="flex items-center gap-1.5 rounded-xl border px-3.5 py-2 text-[12.5px] font-medium transition-colors cursor-pointer {activeTab === tab.id
          ? 'border-accent bg-accent-soft text-ink'
          : 'border-border bg-panel text-ink-muted hover:text-ink'}"
      >
        {#if tab.icon === 'pal'}<Palette size={14} class={activeTab === tab.id ? 'text-accent' : ''} />
        {:else if tab.icon === 'ime'}<Keyboard size={14} class={activeTab === tab.id ? 'text-accent' : ''} />
        {:else if tab.icon === 'rep'}<Wrench size={14} class={activeTab === tab.id ? 'text-accent' : ''} />
        {:else if tab.icon === 'ctx'}<MousePointer2 size={14} class={activeTab === tab.id ? 'text-accent' : ''} />
        {:else if tab.icon === 'hd'}<HardDrive size={14} class={activeTab === tab.id ? 'text-accent' : ''} />
        {:else if tab.icon === 'term'}<Terminal size={14} class={activeTab === tab.id ? 'text-accent' : ''} />
        {:else}<FolderOpen size={14} class={activeTab === tab.id ? 'text-accent' : ''} />{/if}
        <span>{tab.label}</span>
      </button>
    {/each}
  </section>
  {/if}

  {#if activeTab === 'repair'}
    <SystemRepairPanel />
  {:else if activeTab === 'context'}
    <ContextMenuPanel />
  {:else if activeTab === 'ime'}
    <InputMethodPanel />
  {:else if !twData}
    <div class="rounded-xl border border-border bg-panel py-14 text-center text-[13px] text-ink-subtle">正在扫描系统偏好与存储空间…</div>

  <!-- TAB 1: APPEARANCE -->
  {:else if activeTab === 'appearance'}
    <div class="space-y-4">
      {#if isSimple}
        {@const isLight = twData.appearance.appLightTheme && twData.appearance.systemLightTheme}
        <!-- One-click Windows Light / Dark theme cards -->
        <section class="rounded-xl border border-border bg-panel p-5 space-y-3">
          <div class="flex items-center gap-2">
            <Sparkles size={16} class="text-accent" />
            <h3 class="text-[14.5px] font-semibold text-ink">Windows 系统浅色 / 深色模式</h3>
          </div>
          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <button
              type="button"
              onclick={() => void toggleAppearance('windowsThemeLight', true)}
              class="rounded-xl border p-3.5 text-left transition-colors cursor-pointer {isLight ? 'border-accent bg-accent-soft ring-1 ring-accent/25' : 'border-border bg-panel-alt hover:border-border-strong'}"
            >
              <div class="text-[13.5px] font-semibold text-ink">全系统浅色模式</div>
              <div class="mt-0.5 text-[12px] text-ink-subtle">任务栏和窗口统一明亮清爽，适合白天光线充足时使用</div>
            </button>
            <button
              type="button"
              onclick={() => void toggleAppearance('windowsThemeLight', false)}
              class="rounded-xl border p-3.5 text-left transition-colors cursor-pointer {!isLight ? 'border-accent bg-accent-soft ring-1 ring-accent/25' : 'border-border bg-panel-alt hover:border-border-strong'}"
            >
              <div class="text-[13.5px] font-semibold text-ink">全系统深色模式</div>
              <div class="mt-0.5 text-[12px] text-ink-subtle">任务栏和窗口统一柔和暗色，晚上用电脑更不刺眼</div>
            </button>
          </div>
        </section>
      {/if}

      <section class="overflow-hidden rounded-xl border border-border bg-panel">
        <div class="flex items-center justify-between gap-3 border-b border-border px-5 py-3.5">
          <div class="min-w-0 flex-1">
            <h3 class="text-[14px] font-semibold text-ink">资源管理器与任务栏常用开关</h3>
            <p class="text-[11.5px] text-ink-subtle">
              切换「经典完整右键菜单」会自动安全刷新桌面；个别窗口未同步时也可点右侧按钮重载（不会关闭已打开软件）。
            </p>
          </div>
          <button type="button" onclick={() => void restartExplorer()} disabled={!!appStore.busyLabel} class="flex shrink-0 items-center gap-1.5 rounded-lg border border-border bg-panel-alt px-3 py-1.5 text-[12px] font-medium text-ink hover:border-accent/50 cursor-pointer">
            <RotateCcw size={13} /><span>刷新桌面 / 资源管理器</span>
          </button>
        </div>

        {#if twData.appearance.classicContextMenuPartial}
          <div class="flex items-center justify-between gap-3 border-b border-warn/30 bg-warn/10 px-5 py-3 text-[12px]">
            <div class="flex min-w-0 flex-1 items-start gap-2 text-ink">
              <AlertTriangle size={15} class="mt-0.5 shrink-0 text-warn" />
              <div class="min-w-0">
                <div class="font-semibold text-warn">检测到 Win11 26H2 新版右键引擎，旧版单键配置已失效</div>
                <div class="mt-0.5 text-ink-muted">
                  当前仅存在旧版 <code class="font-mono text-[11px]">{'{86ca1aa0-...}'}</code>，缺少 26H2 新增的 <code class="font-mono text-[11px]">{'{51668040-...}'}</code>，因此仍会弹出新版右键菜单。
                </div>
              </div>
            </div>
            <button
              type="button"
              disabled={!!appStore.busyLabel}
              onclick={() => void toggleAppearance('classicContextMenu', true, true)}
              class="shrink-0 rounded-lg border border-warn/50 bg-warn/20 px-3 py-1.5 text-[12px] font-semibold text-warn hover:bg-warn/30 disabled:opacity-50 cursor-pointer transition-colors"
            >
              一键补全 26H2 双键并刷新桌面
            </button>
          </div>
        {/if}

        <div class="divide-y divide-border">
          {#each appearanceItems.filter((it) => !isSimple || !it.expertOnly) as it (it.key)}
            {@const checked = Boolean(twData.appearance[it.field])}
            {@const disabledSwitch =
              !!appStore.busyLabel ||
              (it.key === 'classicTerminalMenu' && !checked && twData.appearance.windowsTerminalInstalled === false)}
            <div class="flex items-center justify-between gap-4 px-5 py-3.5 hover:bg-panel-alt/60">
              <div class="space-y-0.5">
                <div class="flex flex-wrap items-center gap-1.5">
                  <span class="text-[13.5px] font-semibold text-ink">{it.title}</span>
                  {#if it.badge}
                    <span class="rounded-full bg-accent-soft px-2 py-0.5 text-[10px] font-medium text-accent">{it.badge}</span>
                  {/if}
                  {#if it.autoRestartExplorer}
                    <span class="rounded bg-surface px-1.5 py-0.5 text-[10px] text-ink-subtle ring-1 ring-border">切换时自动刷新桌面</span>
                  {/if}
                  {#if it.key === 'classicContextMenu' && twData.appearance.win1126h2MenuEngine && checked}
                    <span class="rounded-full bg-ok/15 px-2 py-0.5 text-[10px] font-medium text-ok">26H2 双引擎已接管</span>
                  {/if}
                </div>
                <p class="text-[12px] text-ink-muted">{it.desc}</p>
                {#if it.key === 'classicContextMenu'}
                  <div class="pt-1">
                    <button
                      type="button"
                      onclick={() => appStore.navigate('system', 'context', '右键菜单管理', 'desktop')}
                      class="inline-flex items-center gap-1 rounded-full border border-accent/35 bg-accent-soft px-2.5 py-0.5 text-[11px] font-medium text-accent hover:opacity-85 cursor-pointer"
                    >
                      <MousePointer2 size={11} />
                      <span>嫌右键项太多？去管理与精简右键菜单 →</span>
                    </button>
                  </div>
                {/if}
                {#if it.key === 'classicTerminalMenu' && twData.appearance.windowsTerminalInstalled === false}
                  <p class="text-[11px] text-warn">未在本机检测到 Windows 终端 (wt.exe)，请先在 Microsoft Store 安装 Windows Terminal。</p>
                {/if}
              </div>
              <button
                type="button"
                role="switch"
                aria-checked={checked}
                aria-label={it.title}
                disabled={disabledSwitch}
                onclick={() => void toggleAppearance(it.key, !checked, Boolean(it.autoRestartExplorer))}
                class="relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors disabled:opacity-45 cursor-pointer {checked ? 'bg-accent' : 'bg-border-strong'}"
              >
                <span class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform {checked ? 'translate-x-5.5' : 'translate-x-0.5'}"></span>
              </button>
            </div>
          {/each}
        </div>
      </section>

      {#if twData.appearance.win1126h2MenuEngine && (!twData.appearance.classicContextMenu || !isSimple)}
        <section class="overflow-hidden rounded-xl border border-border bg-panel">
          <div class="flex flex-wrap items-center justify-between gap-2 border-b border-border px-5 py-3.5">
            <div>
              <div class="flex items-center gap-2">
                <h3 class="text-[14px] font-semibold text-ink">Win11 26H2 原生右键菜单微调</h3>
                <span class="rounded-full bg-accent-soft px-2 py-0.5 text-[10px] font-medium text-accent">
                  {twData.appearance.classicContextMenu ? '关闭经典菜单后生效' : '当前生效中'}
                </span>
              </div>
              <p class="text-[11.5px] text-ink-subtle">
                如果你选择保留 Win11 26H2 现代圆角右键菜单，可直接在这里微调最让人不习惯的几处布局（修改后刷新桌面即可生效）。
              </p>
            </div>
          </div>
          <div class="divide-y divide-border">
            {#each modern26h2MenuItems as item (item.key)}
              {@const checked = Boolean(twData.appearance[item.field])}
              <div class="flex items-center justify-between gap-4 px-5 py-3.5 hover:bg-panel-alt/60">
                <div class="space-y-0.5">
                  <div class="text-[13.5px] font-semibold text-ink">{item.title}</div>
                  <p class="text-[12px] text-ink-muted">{item.desc}</p>
                </div>
                <button
                  type="button"
                  role="switch"
                  aria-checked={checked}
                  aria-label={item.title}
                  disabled={!!appStore.busyLabel}
                  onclick={() => void toggleAppearance(item.key, !checked)}
                  class="relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors disabled:opacity-45 cursor-pointer {checked ? 'bg-accent' : 'bg-border-strong'}"
                >
                  <span class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform {checked ? 'translate-x-5.5' : 'translate-x-0.5'}"></span>
                </button>
              </div>
            {/each}
          </div>
        </section>
      {/if}

      <!-- Graphics / Gaming Hardware Tweaks (Elevated, rollbackable) -->
      <section class="overflow-hidden rounded-xl border border-border bg-panel">
        <div class="flex flex-wrap items-center justify-between gap-2 border-b border-border px-5 py-3.5">
          <div>
            <h3 class="text-[14px] font-semibold text-ink">
              {isSimple ? '显卡与游戏进阶开关（改完需重启，可撤销）' : '显卡调度 / MPO / VBS 虚拟化安全状态'}
            </h3>
            <p class="text-[12px] text-ink-subtle">
              针对双屏/N卡浏览器闪烁与高帧率游戏的常用底层开关；不确定时保持默认即可。
            </p>
          </div>
          <div class="flex flex-wrap items-center gap-1.5 text-[11px]">
            <span class="rounded-full border border-border bg-surface px-2.5 py-0.5 text-ink-subtle">
              VBS：{twData.perf.vbsEnabled === null ? '默认' : twData.perf.vbsEnabled ? '已开启' : '已关闭'}
            </span>
            <span class="rounded-full border border-border bg-surface px-2.5 py-0.5 text-ink-subtle">
              内存完整性 (HVCI)：{twData.perf.hvciEnabled === null ? '默认' : twData.perf.hvciEnabled ? '已开启' : '已关闭'}
            </span>
          </div>
        </div>
        <div class="divide-y divide-border">
          <div class="flex items-center justify-between gap-4 px-5 py-3.5">
            <div class="space-y-0.5">
              <div class="flex flex-wrap items-center gap-1.5">
                <span class="text-[13.5px] font-semibold text-ink">硬件加速 GPU 计划 (HAGS)</span>
                <span class="rounded-full bg-ok/15 px-2 py-0.5 text-[10px] font-medium text-ok">DLSS 帧生成必需</span>
                <span class="rounded bg-warn/15 px-1.5 py-0.5 text-[10px] text-warn">需管理员 · 重启生效</span>
              </div>
              <p class="text-[12px] text-ink-muted">
                让 RTX 40/50 系显卡自行调度显存队列，开启 DLSS 3/4 帧生成必须保持开启；若个别录屏/VR 卡顿可尝试关闭。
              </p>
              {#if !isSimple}
                <div class="font-mono text-[10.5px] text-ink-subtle">HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers\HwSchMode = {twData.perf.hagsEnabled ? 2 : 1}</div>
              {/if}
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={twData.perf.hagsEnabled}
              aria-label="硬件加速 GPU 计划 (HAGS)"
              onclick={() => twData && void togglePerfTweak('hagsEnabled', !twData.perf.hagsEnabled)}
              class="relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors cursor-pointer {twData.perf.hagsEnabled ? 'bg-accent' : 'bg-border-strong'}"
            >
              <span class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform {twData.perf.hagsEnabled ? 'translate-x-5.5' : 'translate-x-0.5'}"></span>
            </button>
          </div>
          <div class="flex items-center justify-between gap-4 px-5 py-3.5">
            <div class="space-y-0.5">
              <div class="flex flex-wrap items-center gap-1.5">
                <span class="text-[13.5px] font-semibold text-ink">禁用多平面叠加 (MPO 防闪屏)</span>
                <span class="rounded bg-accent-soft px-2 py-0.5 text-[10px] font-medium text-accent">双屏/N卡常用修复</span>
                <span class="rounded bg-warn/15 px-1.5 py-0.5 text-[10px] text-warn">需管理员 · 重启生效</span>
              </div>
              <p class="text-[12px] text-ink-muted">
                平时看视频、切窗口或用 Chrome/Edge 偶尔黑屏闪烁、掉帧卡顿时开启此项可显著缓解（无闪烁问题保持关闭即可）。
              </p>
              {#if !isSimple}
                <div class="font-mono text-[10.5px] text-ink-subtle">HKLM\SOFTWARE\Microsoft\Windows\Dwm\OverlayTestMode = {twData.perf.mpoDisabled ? '5 (已禁用 MPO)' : '未设置 (默认)'}</div>
              {/if}
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={twData.perf.mpoDisabled}
              aria-label="禁用多平面叠加 (MPO 防闪屏)"
              onclick={() => twData && void togglePerfTweak('mpoDisabled', !twData.perf.mpoDisabled)}
              class="relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors cursor-pointer {twData.perf.mpoDisabled ? 'bg-accent' : 'bg-border-strong'}"
            >
              <span class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform {twData.perf.mpoDisabled ? 'translate-x-5.5' : 'translate-x-0.5'}"></span>
            </button>
          </div>
        </div>
      </section>
    </div>

  <!-- TAB 2: STORAGE CLEANUP -->
  {:else if activeTab === 'storage'}
    <section class="overflow-hidden rounded-xl border border-border bg-panel">
      <div class="border-b border-border px-5 py-4">
        <h3 class="text-[14.5px] font-semibold text-ink">存储占用查看与安全清理</h3>
        <p class="text-[12px] text-ink-subtle">只清理安全的系统临时缓存与回收站，绝不会碰你的文档、照片或软件存档；正在使用的文件会自动跳过。</p>
      </div>
      <div class="divide-y divide-border">
        {#each twData.storage as s (s.id)}
          <div class="flex flex-wrap items-center justify-between gap-4 px-5 py-3.5 hover:bg-panel-alt/60">
            <div class="min-w-0 flex-1 space-y-0.5">
              <div class="flex flex-wrap items-center gap-2">
                <span class="text-[13.5px] font-semibold text-ink">{s.label}</span>
                <span class="rounded-full bg-surface px-2 py-0.5 text-[10.5px] text-ink-muted ring-1 ring-border">{s.advice}</span>
                {#if s.needsElevation && !isSimple}
                  <span class="rounded bg-warn/15 px-1.5 py-0.5 text-[10px] text-warn">UAC</span>
                {/if}
              </div>
              <p class="text-[12px] text-ink-muted">{s.friendlyDesc}</p>
              {#if !isSimple}
                <div class="font-mono text-[10.5px] text-ink-subtle">{s.path} · {s.fileCount} 个文件</div>
              {/if}
            </div>

            <div class="flex shrink-0 items-center gap-3">
              <span class="font-mono text-[14px] font-semibold tabular-nums text-ink">{formatBytes(s.sizeBytes)}</span>
              {#if s.canClean}
                {#if confirmCleanId === s.id}
                  <button type="button" onclick={() => void cleanStorage(s)} class="rounded-lg bg-danger px-3 py-1.5 text-[12px] font-medium text-white cursor-pointer">确定清理</button>
                  <button type="button" onclick={() => (confirmCleanId = null)} class="rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[12px] text-ink-subtle cursor-pointer">取消</button>
                {:else}
                  <button
                    type="button"
                    onclick={() => (confirmCleanId = s.id)}
                    disabled={!!appStore.busyLabel}
                    class="rounded-lg border border-border bg-panel-alt px-3 py-1.5 text-[12px] font-medium text-ink hover:border-accent hover:text-accent cursor-pointer"
                  >
                    {s.id === 'recycle_bin' ? '清空' : '清理'}
                  </button>
                {/if}
              {:else if s.id === 'hiberfil'}
                <button type="button" onclick={() => appStore.navigate('power')} class="rounded-lg border border-border bg-panel px-2.5 py-1 text-[11.5px] text-accent hover:border-accent cursor-pointer">去电源页</button>
              {/if}
            </div>
          </div>
        {/each}
      </div>
    </section>

  <!-- TAB 3: WSL2 -->
  {:else if activeTab === 'wsl'}
    <div class="space-y-4">
      <section class="rounded-xl border border-border bg-panel p-5 space-y-3.5">
        <div class="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h3 class="text-[14.5px] font-semibold text-ink">WSL2 Linux 子系统运行状态</h3>
            <p class="text-[12px] text-ink-subtle">发现任务管理器里 <code class="font-mono">vmmem</code> 吃掉好几个 G 内存时，点右侧按钮一键关停立刻释放。</p>
          </div>
          <button
            type="button"
            onclick={() => void shutdownWsl()}
            disabled={!twData.wsl.installed || !!appStore.busyLabel}
            class="flex items-center gap-1.5 rounded-lg border border-warn/45 bg-warn/10 px-3.5 py-2 text-[12.5px] font-medium text-warn hover:opacity-85 disabled:opacity-40 cursor-pointer"
          >
            <Power size={14} /><span>一键关闭 WSL2 释放内存</span>
          </button>
        </div>

        {#if twData.wsl.distros.length === 0}
          <div class="rounded-lg border border-border bg-surface/60 py-6 text-center text-[12.5px] text-ink-subtle">
            {twData.wsl.installed ? '已启用 WSL，但尚未安装任何 Linux 发行版。' : '未检测到 WSL 发行版。'}
          </div>
        {:else}
          <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2 lg:grid-cols-3">
            {#each twData.wsl.distros as d (d.name)}
              {@const running = d.state.toLowerCase() === 'running'}
              <div class="flex items-center justify-between rounded-xl border border-border bg-panel-alt px-4 py-3">
                <div>
                  <div class="flex items-center gap-1.5 text-[13.5px] font-semibold text-ink">
                    <span>{d.name}</span>
                    {#if d.isDefault}<span class="rounded bg-accent-soft px-1.5 py-0.5 text-[10px] text-accent">默认</span>{/if}
                  </div>
                  <div class="text-[11px] text-ink-subtle">WSL {d.version}</div>
                </div>
                <span class="rounded-full px-2.5 py-0.5 text-[11px] font-medium {running ? 'bg-ok/15 text-ok' : 'bg-surface text-ink-subtle ring-1 ring-border'}">
                  {running ? '运行中' : '已停止'}
                </span>
              </div>
            {/each}
          </div>
        {/if}
      </section>

      {#if wslDraft}
        <section class="rounded-xl border border-border bg-panel p-5 space-y-4">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <div>
              <h3 class="text-[14.5px] font-semibold text-ink">{isSimple ? '限制 WSL2 内存与 CPU 占用' : '.wslconfig 虚拟机配置编辑器'}</h3>
              <p class="text-[12px] text-ink-subtle">
                {isSimple ? '针对 32GB 内存电脑，限制在 8GB–16GB 并开启自动回收，平时不会拖慢游戏和浏览器。' : `文件位置：${twData.wsl.configPath}（保存后自动备份快照，需重启 WSL2 生效）`}
              </p>
            </div>
            <button type="button" onclick={() => void saveWslConfig(false)} disabled={!!appStore.busyLabel} class="flex items-center gap-1.5 rounded-lg bg-accent px-4 py-1.5 text-[12.5px] font-medium text-accent-ink cursor-pointer">
              <Save size={14} /><span>保存配置</span>
            </button>
          </div>

          <!-- One-click presets for 32GB desktop -->
          <div class="flex flex-wrap items-center gap-2 text-[12px]">
            <span class="text-ink-subtle">推荐预设：</span>
            <button type="button" onclick={() => applyWslPreset('6GB', '4', 'gradual')} class="rounded-full border border-border bg-surface px-3 py-1 text-ink-muted hover:text-ink cursor-pointer">轻度省内存 (6GB / 4核)</button>
            <button type="button" onclick={() => applyWslPreset('12GB', '8', 'gradual')} class="rounded-full border border-border bg-surface px-3 py-1 text-ink-muted hover:text-ink cursor-pointer">均衡开发推荐 (12GB / 8核)</button>
            <button type="button" onclick={() => applyWslPreset('20GB', '16', 'dropcache')} class="rounded-full border border-border bg-surface px-3 py-1 text-ink-muted hover:text-ink cursor-pointer">重度编译/Docker (20GB / 16核)</button>
          </div>

          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3 text-[12.5px]">
            <div>
              <label class="mb-1 block font-medium text-ink" for="w-mem">最大内存上限（留空=系统默认）</label>
              <input id="w-mem" bind:value={wslDraft.memory} placeholder="如 8GB / 12GB" class="w-full rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-ink outline-none focus:border-accent" />
            </div>
            <div>
              <label class="mb-1 block font-medium text-ink" for="w-cpu">最多可用 CPU 核数</label>
              <input id="w-cpu" bind:value={wslDraft.processors} placeholder="如 8 / 12" class="w-full rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-ink outline-none focus:border-accent" />
            </div>
            <div>
              <label class="mb-1 block font-medium text-ink" for="w-rec">空闲内存自动回收</label>
              <select id="w-rec" bind:value={wslDraft.autoMemoryReclaim} class="w-full rounded-lg border border-border bg-surface px-2.5 py-1.5 text-ink outline-none">
                <option value="gradual">缓和自动回收（推荐）</option>
                <option value="dropcache">激进立刻回收</option>
                <option value="disabled">关闭</option>
              </select>
            </div>
            {#if !isSimple}
              <div>
                <label class="mb-1 block font-medium text-ink" for="w-swap">虚拟交换空间 (swap)</label>
                <input id="w-swap" bind:value={wslDraft.swap} placeholder="如 4GB 或 0" class="w-full rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-ink outline-none" />
              </div>
              <div>
                <label class="mb-1 block font-medium text-ink" for="w-net">网络模式 (networkingMode)</label>
                <select id="w-net" bind:value={wslDraft.networkingMode} class="w-full rounded-lg border border-border bg-surface px-2.5 py-1.5 text-ink outline-none">
                  <option value="nat">NAT（默认）</option>
                  <option value="mirrored">Mirrored（镜像网络，代理友好）</option>
                </select>
              </div>
              <div class="flex flex-col justify-end gap-1.5 text-[12px]">
                <label class="flex items-center gap-2 cursor-pointer"><input type="checkbox" bind:checked={wslDraft.dnsTunneling} class="accent-accent" /><span>DNS Tunneling</span></label>
                <label class="flex items-center gap-2 cursor-pointer"><input type="checkbox" bind:checked={wslDraft.sparseVhd} class="accent-accent" /><span>稀疏磁盘自动收缩 (sparseVhd)</span></label>
              </div>
            {/if}
          </div>
        </section>
      {/if}
    </div>

  <!-- TAB 4: PATH -->
  {:else}
    <section class="rounded-xl border border-border bg-panel p-5 space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h3 class="text-[14.5px] font-semibold text-ink">PATH 环境变量可视化编辑</h3>
          <p class="text-[12px] text-ink-subtle">告诉命令行去哪里找 <code class="font-mono">python / node / git</code> 等工具；标红表示该文件夹已经不存在，保存前自动备份。</p>
        </div>
        <div class="flex flex-wrap items-center gap-2">
          <div class="flex rounded-lg border border-border bg-surface p-0.5 text-[12px]">
            <button type="button" onclick={() => switchPathScope('user')} class="rounded px-2.5 py-1 font-medium cursor-pointer {pathScope === 'user' ? 'bg-panel text-ink shadow-2xs' : 'text-ink-subtle'}">当前用户</button>
            <button type="button" onclick={() => switchPathScope('system')} class="rounded px-2.5 py-1 font-medium cursor-pointer {pathScope === 'system' ? 'bg-panel text-accent shadow-2xs' : 'text-ink-subtle'}">系统全局 (UAC)</button>
          </div>
          <button type="button" onclick={dedupePathLines} class="rounded-lg border border-border bg-panel-alt px-2.5 py-1.5 text-[12px] text-ink-muted hover:text-ink cursor-pointer">一键去重</button>
          <button type="button" onclick={removeBrokenPathLines} class="rounded-lg border border-border bg-panel-alt px-2.5 py-1.5 text-[12px] text-warn hover:border-warn/50 cursor-pointer">清理失效项</button>
          <button type="button" onclick={() => void savePath()} disabled={!!appStore.busyLabel} class="flex items-center gap-1 rounded-lg bg-accent px-3.5 py-1.5 text-[12px] font-medium text-accent-ink cursor-pointer">
            <Save size={13.5} /><span>保存 PATH</span>
          </button>
        </div>
      </div>

      <div class="flex gap-2">
        <input bind:value={newPathInput} placeholder="粘贴要新增的文件夹路径（自动去掉引号）…" class="min-w-0 flex-1 rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent" />
        <button type="button" onclick={addPathLine} class="flex items-center gap-1 rounded-lg border border-accent bg-accent-soft px-3 py-1.5 text-[12px] font-medium text-accent cursor-pointer">
          <Plus size={13.5} /><span>添加</span>
        </button>
      </div>

      <div class="max-h-[55vh] overflow-y-auto divide-y divide-border rounded-xl border border-border">
        {#each pathLines as line, idx}
          {@const meta = currentRefMap.get(line)}
          <div class="flex items-center gap-2 px-3.5 py-2 text-[12px] hover:bg-panel-alt/60">
            <span class="w-6 shrink-0 font-mono text-[10.5px] text-ink-subtle">{idx + 1}</span>
            <input
              value={line}
              oninput={(e) => { pathLines[idx] = e.currentTarget.value; }}
              class="min-w-0 flex-1 rounded border border-transparent bg-transparent px-1.5 py-0.5 font-mono text-ink outline-none focus:border-accent focus:bg-surface"
            />
            {#if meta && !meta.exists}
              <span class="inline-flex shrink-0 items-center gap-1 rounded bg-danger/15 px-1.5 py-0.5 text-[10px] font-medium text-danger"><AlertTriangle size={10} /> 路径不存在</span>
            {/if}
            {#if meta && meta.isDuplicate}
              <span class="shrink-0 rounded bg-warn/15 px-1.5 py-0.5 text-[10px] font-medium text-warn">重复</span>
            {/if}
            <button type="button" onclick={() => movePath(idx, -1)} disabled={idx === 0} class="p-1 text-ink-subtle hover:text-ink disabled:opacity-30 cursor-pointer"><ArrowUp size={12} /></button>
            <button type="button" onclick={() => movePath(idx, 1)} disabled={idx === pathLines.length - 1} class="p-1 text-ink-subtle hover:text-ink disabled:opacity-30 cursor-pointer"><ArrowDown size={12} /></button>
            <button type="button" onclick={() => { pathLines = pathLines.filter((_, i) => i !== idx); }} class="p-1 text-ink-subtle hover:text-danger cursor-pointer"><Trash2 size={12} /></button>
          </div>
        {/each}
      </div>
    </section>

    <TweaksExtraPanels mode="env" />
  {/if}

  {#if isSimple && ['appearance', 'storage', 'wsl'].includes(activeTab)}
    <div class="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-dashed border-border bg-surface/50 px-4 py-3 text-[12px] text-ink-subtle">
      <span>{activeTab === 'appearance' ? '专业模式可分别设置应用和任务栏的外观。' : activeTab === 'storage' ? '专业模式可查看磁盘路径。' : '专业模式可配置 WSL2 镜像网络与稀疏磁盘。'}</span>
      <button type="button" onclick={() => void appStore.setUiMode('expert')} class="shrink-0 font-medium text-accent hover:underline cursor-pointer">
        需要时点此切换到专业模式 →
      </button>
    </div>
  {/if}
</div>
