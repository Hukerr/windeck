<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import {
    Activity,
    AlertTriangle,
    CheckCircle2,
    ChevronDown,
    ChevronRight,
    Copy,
    Crosshair,
    Eye,
    EyeOff,
    Keyboard,
    Monitor,
    MousePointer,
    Plus,
    RefreshCw,
    Search,
    Shield,
    ShieldAlert,
    ShieldCheck,
    Trash2,
    Unlock,
    Volume2,
    X,
    Zap,
  } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { appStore } from '../../lib/stores/app.svelte';
  import type {
    CursorBinarySuspect,
    CursorGuardConfig,
    CursorGuardStatus,
    CursorGuardTick,
    CursorLockEvent,
    CursorSnapshot,
    CursorWindowMatch,
    ScreenRect,
  } from '../../lib/types';

  let { isSimple }: { isSimple: boolean } = $props();

  const HOTKEY_OPTIONS = [
    { id: 'ctrl_alt_shift_u', label: 'Ctrl + Alt + Shift + U', badge: '推荐' },
    { id: 'ctrl_alt_u', label: 'Ctrl + Alt + U', badge: '' },
    { id: 'ctrl_alt_f12', label: 'Ctrl + Alt + F12', badge: '' },
    { id: 'ctrl_alt_home', label: 'Ctrl + Alt + Home', badge: '' },
  ];

  const POLL_OPTIONS = [
    { v: 100, label: '100 ms' },
    { v: 150, label: '150 ms（推荐）' },
    { v: 250, label: '250 ms' },
    { v: 500, label: '500 ms' },
  ];

  const DELAY_OPTIONS = [
    { v: 0, label: '立即' },
    { v: 200, label: '200 ms' },
    { v: 400, label: '400 ms（推荐）' },
    { v: 1000, label: '1 秒' },
    { v: 2000, label: '2 秒' },
  ];

  const SIZE_PRESETS = [
    { label: '1280×720', w: 1280, h: 720, tol: 40 },
    { label: '1920×1080', w: 1920, h: 1080, tol: 40 },
    { label: '800×600', w: 800, h: 600, tol: 40 },
    { label: '所有居中窗口', w: 0, h: 0, tol: 24 },
  ];

  let status = $state<CursorGuardStatus | null>(null);
  let snapshot = $state<CursorSnapshot | null>(null);
  let events = $state<CursorLockEvent[]>([]);
  let loading = $state(false);
  let saving = $state(false);
  let unlocking = $state(false);
  let elevBusy = $state(false);

  // Selected event for SVG map replay & detail expansion
  let selectedEventId = $state<string | null>(null);
  let expandedEvents = $state<Record<string, boolean>>({});
  let wlDraft = $state('');
  let showWhitelist = $state(false);
  let showBoundary = $state(false);

  // On-demand window size scanner
  let scanW = $state(1280);
  let scanH = $state(720);
  let scanTol = $state(40);
  let scanIncludeHidden = $state(true);
  let sizeHits = $state<CursorWindowMatch[] | null>(null);
  let sizeScanning = $state(false);

  // On-demand binary marker scanner
  let binSuspects = $state<CursorBinarySuspect[] | null>(null);
  let binScanning = $state(false);

  // Two-step process termination confirmation (only for non-system explicit user action)
  let confirmKillKey = $state<string | null>(null);

  let unlistenTick: UnlistenFn | null = null;
  let unlistenCfg: UnlistenFn | null = null;

  let cfg = $derived(status?.config ?? null);
  let previewEvent = $derived(
    selectedEventId ? (events.find((e) => e.id === selectedEventId) ?? null) : null,
  );
  let isLiveClipped = $derived(snapshot?.isClipped ?? false);

  function fmtRect(r: ScreenRect | null | undefined): string {
    if (!r) return '—';
    return `(${r.left}, ${r.top}) → (${r.right}, ${r.bottom})`;
  }

  function fmtSize(r: ScreenRect | null | undefined): string {
    if (!r) return '—';
    return `${r.width} × ${r.height}`;
  }

  function kindMeta(kind: string, unlocked: boolean): { label: string; cls: string } {
    switch (kind) {
      case 'auto_unlocked':
        return unlocked
          ? { label: '已自动解锁', cls: 'bg-ok/15 text-ok border-ok/35' }
          : { label: '自动解锁被重锁', cls: 'bg-danger/15 text-danger border-danger/35' };
      case 'hotkey_unlocked':
        return unlocked
          ? { label: '热键解锁', cls: 'bg-accent-soft text-accent border-accent/35' }
          : { label: '热键解锁被重锁', cls: 'bg-danger/15 text-danger border-danger/35' };
      case 'tray_unlocked':
        return { label: '托盘解锁', cls: 'bg-accent-soft text-accent border-accent/35' };
      case 'manual_unlocked':
        return unlocked
          ? { label: '手动解锁', cls: 'bg-ok/15 text-ok border-ok/35' }
          : { label: '手动解锁被重锁', cls: 'bg-danger/15 text-danger border-danger/35' };
      case 'released':
        return { label: '自行释放', cls: 'bg-surface text-ink-muted border-border' };
      default:
        return { label: '捕获锁定', cls: 'bg-danger/15 text-danger border-danger/35' };
    }
  }

  function confMeta(conf: string): { label: string; cls: string } {
    if (conf === 'high') return { label: '高置信度', cls: 'text-danger bg-danger/12 border-danger/30' };
    if (conf === 'medium') return { label: '中置信度', cls: 'text-warn bg-warn/12 border-warn/30' };
    if (conf === 'low') return { label: '低置信度', cls: 'text-ink-muted bg-surface border-border' };
    return { label: '未知来源', cls: 'text-ink-subtle bg-surface border-border' };
  }

  function matchKindLabel(k: string): string {
    switch (k) {
      case 'exact_client':
        return '客户区精确一致';
      case 'exact_rect':
        return '外框精确一致';
      case 'child_exact':
        return '前台子控件精确一致';
      case 'near_client':
        return '客户区近似';
      case 'near_rect':
        return '外框近似';
      case 'same_size':
        return '同尺寸';
      case 'contains_clip':
        return '紧贴包裹';
      case 'foreground':
        return '前台焦点';
      case 'capture':
        return '鼠标捕获 (Capture)';
      case 'under_cursor':
        return '光标正下方';
      case 'size_scan':
        return '尺寸匹配';
      default:
        return k;
    }
  }

  function formatDuration(ms: number | null): string {
    if (ms === null || ms === undefined) return '';
    if (ms < 1000) return `${ms} ms`;
    return `${(ms / 1000).toFixed(1)} s`;
  }

  // SVG Virtual Desktop layout geometry
  const MAP_W = 540;
  const MAP_H = 178;
  const MAP_PAD = 12;

  let mapGeom = $derived.by(() => {
    const fallbackMons = [
      {
        deviceName: 'DISPLAY1',
        isPrimary: true,
        monitor: { left: 0, top: 0, right: 3840, bottom: 2160, width: 3840, height: 2160 },
        work: { left: 0, top: 0, right: 3840, bottom: 2088, width: 3840, height: 2088 },
      },
    ];
    const mons = snapshot && snapshot.monitors.length > 0 ? snapshot.monitors : fallbackMons;
    const activeClip =
      previewEvent?.clipRect ?? (snapshot?.isClipped ? snapshot.clipRect : null);
    const activeCursor = previewEvent
      ? { x: previewEvent.cursorX, y: previewEvent.cursorY }
      : snapshot
        ? { x: snapshot.cursorX, y: snapshot.cursorY }
        : null;

    let minX = Infinity;
    let minY = Infinity;
    let maxX = -Infinity;
    let maxY = -Infinity;
    for (const m of mons) {
      minX = Math.min(minX, m.monitor.left);
      minY = Math.min(minY, m.monitor.top);
      maxX = Math.max(maxX, m.monitor.right);
      maxY = Math.max(maxY, m.monitor.bottom);
    }
    if (activeClip && activeClip.width > 0 && activeClip.height > 0) {
      minX = Math.min(minX, activeClip.left);
      minY = Math.min(minY, activeClip.top);
      maxX = Math.max(maxX, activeClip.right);
      maxY = Math.max(maxY, activeClip.bottom);
    }
    const spanW = Math.max(1, maxX - minX);
    const spanH = Math.max(1, maxY - minY);
    const scale = Math.min((MAP_W - MAP_PAD * 2) / spanW, (MAP_H - MAP_PAD * 2) / spanH);
    const offX = (MAP_W - spanW * scale) / 2;
    const offY = (MAP_H - spanH * scale) / 2;
    const px = (x: number) => offX + (x - minX) * scale;
    const py = (y: number) => offY + (y - minY) * scale;
    const pw = (w: number) => Math.max(2, w * scale);
    const ph = (h: number) => Math.max(2, h * scale);

    return {
      monitors: mons.map((m) => ({
        ...m,
        x: px(m.monitor.left),
        y: py(m.monitor.top),
        w: pw(m.monitor.width),
        h: ph(m.monitor.height),
      })),
      clipBox:
        activeClip && activeClip.width > 0 && activeClip.height > 0
          ? {
              x: px(activeClip.left),
              y: py(activeClip.top),
              w: Math.max(6, activeClip.width * scale),
              h: Math.max(6, activeClip.height * scale),
              raw: activeClip,
              isReplay: previewEvent !== null,
            }
          : null,
      cursorPt: activeCursor ? { x: px(activeCursor.x), y: py(activeCursor.y) } : null,
      virtBox:
        snapshot && snapshot.virtualRect.width > 0
          ? {
              x: px(snapshot.virtualRect.left),
              y: py(snapshot.virtualRect.top),
              w: pw(snapshot.virtualRect.width),
              h: ph(snapshot.virtualRect.height),
            }
          : null,
    };
  });

  async function loadStatus() {
    if (!appStore.inTauri) return;
    loading = true;
    try {
      const st = await api.getCursorGuardStatus();
      status = st;
      snapshot = st.snapshot;
      events = st.events ?? [];
    } catch (err) {
      appStore.pushToast('error', `读取鼠标锁定监控状态失败：${formatApiError(err)}`);
    } finally {
      loading = false;
    }
  }

  async function refreshSnapshot() {
    if (!appStore.inTauri) return;
    loading = true;
    try {
      snapshot = await api.inspectCursorNow();
      selectedEventId = null;
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      loading = false;
    }
  }

  async function savePatch(patch: Partial<CursorGuardConfig>, toastMsg?: string) {
    if (!cfg || !appStore.inTauri) return;
    saving = true;
    try {
      const next: CursorGuardConfig = { ...cfg, ...patch };
      const st = await api.saveCursorGuardConfig(next);
      status = st;
      snapshot = st.snapshot;
      events = st.events ?? events;
      if (st.hotkeyError && patch.hotkeyEnabled !== false) {
        appStore.pushToast('warn', st.hotkeyError);
      } else if (toastMsg) {
        appStore.pushToast('ok', toastMsg);
      }
    } catch (err) {
      appStore.pushToast('error', `保存配置失败：${formatApiError(err)}`);
    } finally {
      saving = false;
    }
  }

  async function unlockNow() {
    if (!appStore.inTauri || unlocking) return;
    unlocking = true;
    try {
      const res = await api.unlockCursorNow();
      appStore.pushToast(res.stillClipped ? 'warn' : res.wasClipped ? 'ok' : 'info', res.message);
      await loadStatus();
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      unlocking = false;
    }
  }

  async function clearEvents() {
    if (!appStore.inTauri) return;
    try {
      await api.clearCursorGuardEvents();
      events = [];
      selectedEventId = null;
      if (status) {
        status = { ...status, events: [], totalDetections: 0, totalUnlocks: 0 };
      }
      appStore.pushToast('info', '已清空鼠标锁定捕获日志');
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    }
  }

  async function addWhitelist(rawName: string) {
    if (!cfg) return;
    const clean = rawName.trim().toLowerCase();
    if (!clean) return;
    if (cfg.whitelist.some((w) => w.toLowerCase() === clean)) {
      appStore.pushToast('info', `${clean} 已在白名单中`);
      wlDraft = '';
      return;
    }
    wlDraft = '';
    await savePatch(
      { whitelist: [...cfg.whitelist, clean] },
      `已将 ${clean} 加入自动解锁白名单（仍会记录抓凶日志）`,
    );
  }

  async function removeWhitelist(name: string) {
    if (!cfg) return;
    await savePatch(
      { whitelist: cfg.whitelist.filter((w) => w !== name) },
      `已从白名单移除 ${name}`,
    );
  }

  async function runSizeScan(w = scanW, h = scanH, tol = scanTol) {
    if (!appStore.inTauri || sizeScanning) return;
    scanW = w;
    scanH = h;
    scanTol = tol;
    sizeScanning = true;
    try {
      sizeHits = await api.scanWindowsBySize(w, h, tol, scanIncludeHidden);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      sizeScanning = false;
    }
  }

  async function runBinaryScan() {
    if (!appStore.inTauri || binScanning) return;
    binScanning = true;
    try {
      binSuspects = await api.scanCursorSuspectProcesses();
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      binScanning = false;
    }
  }

  function formatWindowLine(tag: string, w: CursorWindowMatch): string {
    const vis = w.visible ? (w.cloaked ? 'cloaked' : 'vis') : 'hidden';
    const cli = w.clientRect ? ` client=${fmtRect(w.clientRect)}[${fmtSize(w.clientRect)}]` : '';
    const pathPart = w.exePath ? ` path=${w.exePath}` : '';
    return `  - [${tag}] ${w.processName} (PID ${w.pid}, ${vis}, cls=${w.className || '—'}) rect=${fmtRect(w.windowRect)}[${fmtSize(w.windowRect)}]${cli}${w.title ? ` title="${w.title}"` : ''}${pathPart}`;
  }

  function buildSanitizedReport(ev: CursorLockEvent): string {
    const lines: string[] = [
      `[WinDeck CursorGuard] ${ev.dateTime} (${ev.timestamp})`,
      `类型: ${kindMeta(ev.kind, ev.unlocked).label}${ev.repeatCount > 1 ? ` ×${ev.repeatCount}` : ''}${ev.durationMs !== null ? ` · 持续 ${formatDuration(ev.durationMs)}` : ''}`,
      `锁定矩形: ${fmtRect(ev.clipRect)} [${fmtSize(ev.clipRect)}]`,
      `虚拟桌面: ${fmtRect(ev.virtualRect)} [${fmtSize(ev.virtualRect)}]`,
      `光标坐标: (${ev.cursorX}, ${ev.cursorY})`,
      `主嫌疑: ${ev.suspectProcess ?? '未知'}${ev.suspectPid ? ` (PID ${ev.suspectPid})` : ''} [${ev.suspectConfidence}]`,
    ];
    if (ev.skippedReason) lines.push(`放行原因: ${ev.skippedReason}`);
    if (ev.foreground) lines.push(formatWindowLine('前台', ev.foreground));
    if (ev.captureWindow) lines.push(formatWindowLine('捕获', ev.captureWindow));
    if (ev.underCursor) lines.push(formatWindowLine('光标下', ev.underCursor));
    for (const m of ev.matchedWindows) {
      lines.push(formatWindowLine(`${matchKindLabel(m.matchKind)}:${m.score}`, m));
    }
    return lines.join('\n');
  }

  async function copyText(text: string, label: string) {
    try {
      await navigator.clipboard.writeText(text);
      appStore.pushToast('ok', `已复制${label}（路径已自动脱敏为 %USERPROFILE%）`);
    } catch {
      appStore.pushToast('error', '写入剪贴板失败');
    }
  }

  async function copyAllEvents() {
    if (events.length === 0) return;
    const text = events.slice(0, 10).map(buildSanitizedReport).join('\n\n---\n\n');
    await copyText(text, `最近 ${Math.min(10, events.length)} 条脱敏报告`);
  }

  async function terminateSuspect(pid: number, processName: string) {
    const key = `${pid}:${processName}`;
    if (confirmKillKey !== key) {
      confirmKillKey = key;
      setTimeout(() => {
        if (confirmKillKey === key) confirmKillKey = null;
      }, 5000);
      return;
    }
    confirmKillKey = null;
    try {
      const res = await api.executeAction('toolbox.file_lock.kill', { pid, processName });
      appStore.pushToast('ok', res.message);
      await appStore.refreshAudits();
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    }
  }

  async function elevateSelf() {
    if (!appStore.inTauri || elevBusy) return;
    elevBusy = true;
    try {
      const msg = await api.restartAsAdmin('toolbox:cursor');
      appStore.pushToast('info', msg);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      elevBusy = false;
    }
  }

  function toggleExpand(id: string) {
    expandedEvents = { ...expandedEvents, [id]: !expandedEvents[id] };
  }

  onMount(async () => {
    await loadStatus();
    if (!appStore.inTauri) return;
    unlistenTick = await listen<CursorGuardTick>('windeck://cursor-tick', (e) => {
      const t = e.payload;
      if (!t) return;
      snapshot = t.snapshot;
      if (status) {
        status = {
          ...status,
          running: t.running,
          hotkeyActive: t.hotkeyActive,
          hotkeyError: t.hotkeyError,
          totalDetections: t.totalDetections,
          totalUnlocks: t.totalUnlocks,
          snapshot: t.snapshot,
        };
      }
      if (t.updatedEvents) {
        void loadStatus();
      }
    });
    unlistenCfg = await listen<CursorGuardConfig>('windeck://cursor-config', (e) => {
      if (e.payload && status) {
        status = { ...status, config: e.payload, running: e.payload.enabled };
      }
    });
  });

  onDestroy(() => {
    unlistenTick?.();
    unlistenCfg?.();
  });
</script>

<div class="space-y-4" data-qs-busy={confirmKillKey ? true : undefined}>
  <!-- Main Guard Card -->
  <div class="rounded-xl border border-border bg-panel p-4 space-y-4">
    <!-- Header + primary actions -->
    <div class="flex flex-wrap items-start justify-between gap-3">
      <div class="min-w-[280px] flex-1 space-y-1">
        <div class="flex flex-wrap items-center gap-2">
          <div class="flex h-7 w-7 items-center justify-center rounded-lg border border-border bg-surface text-accent">
            <Crosshair size={15} />
          </div>
          <h3 class="text-[14.5px] font-semibold text-ink">
            {isSimple ? '鼠标被框住抓凶与解锁' : '鼠标锁定守护 · ClipCursor 抓凶与解锁'}
          </h3>
          {#if isLiveClipped}
            <span class="inline-flex items-center gap-1 rounded-full border border-danger/40 bg-danger/15 px-2.5 py-0.5 text-[11px] font-semibold text-danger">
              <AlertTriangle size={11.5} />
              正在被限制 ({fmtSize(snapshot?.clipRect)})
            </span>
          {:else if cfg?.enabled}
            <span class="inline-flex items-center gap-1 rounded-full border border-ok/35 bg-ok/12 px-2.5 py-0.5 text-[11px] font-medium text-ok">
              <CheckCircle2 size={11.5} />
              后台蹲守中 · 全屏正常
            </span>
          {:else}
            <span class="inline-flex items-center gap-1 rounded-full border border-border bg-surface px-2.5 py-0.5 text-[11px] text-ink-subtle">
              未开启蹲守（零后台唤醒）
            </span>
          {/if}
        </div>
        <p class="text-[12px] text-ink-subtle">
          实时检测把鼠标限制在小方框里的 <code class="font-mono text-[11px]">ClipCursor</code> 调用，无需切窗自动抓取前台/捕获/同尺寸窗口（含隐藏窗口），支持热键或自动一键释放。
        </p>
      </div>

      <div class="flex flex-wrap items-center gap-2 shrink-0">
        <button
          type="button"
          onclick={() => void unlockNow()}
          disabled={unlocking || !appStore.inTauri}
          class="flex items-center gap-1.5 rounded-lg px-3.5 py-2 text-[12.5px] font-semibold text-white transition-all cursor-pointer disabled:opacity-50 {isLiveClipped
            ? 'bg-danger hover:opacity-95 shadow-sm'
            : 'bg-accent hover:opacity-90'}"
        >
          <Unlock size={14} />
          <span>{unlocking ? '解锁中…' : '立即解除鼠标锁定'}</span>
        </button>

        <button
          type="button"
          onclick={() =>
            void savePatch(
              { enabled: !(cfg?.enabled ?? false) },
              cfg?.enabled
                ? '已停止后台鼠标锁定蹲守（线程已挂起）'
                : '已开启后台鼠标锁定蹲守，复现时将自动抓获真凶',
            )}
          disabled={saving || !cfg}
          class="flex items-center gap-1.5 rounded-lg border px-3 py-2 text-[12.5px] font-medium transition-colors cursor-pointer disabled:opacity-50 {cfg?.enabled
            ? 'border-ok/40 bg-ok/12 text-ok hover:bg-ok/18'
            : 'border-border bg-surface text-ink hover:border-border-strong'}"
        >
          <Activity size={13.5} />
          <span>{cfg?.enabled ? '停止蹲守' : '开启后台蹲守'}</span>
        </button>

        <button
          type="button"
          onclick={() => void refreshSnapshot()}
          disabled={loading || !appStore.inTauri}
          title="重新读取当前 ClipCursor 物理坐标"
          class="rounded-lg border border-border bg-surface p-2 text-ink-muted hover:text-ink disabled:opacity-40 cursor-pointer"
        >
          <RefreshCw size={14} class={loading ? 'animate-spin' : ''} />
        </button>
      </div>
    </div>

    {#if status && !status.isSelfElevated}
      <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-warn/35 bg-warn/10 px-3 py-2 text-[12px] text-ink">
        <div class="flex items-center gap-2">
          <ShieldAlert size={14} class="shrink-0 text-warn" />
          <span>当前为普通权限：可读取锁定范围与解锁，但部分管理员窗口的 exe 路径可能无法读取。</span>
        </div>
        <button
          type="button"
          onclick={() => void elevateSelf()}
          disabled={elevBusy}
          class="rounded-md border border-warn/40 bg-panel px-2.5 py-1 text-[11.5px] font-medium text-warn hover:bg-warn/15 cursor-pointer"
        >
          {elevBusy ? '重启中…' : '以管理员重启'}
        </button>
      </div>
    {/if}

    <!-- KPI strip -->
    <div class="grid gap-2.5 sm:grid-cols-2 lg:grid-cols-4">
      <div class="rounded-xl border border-border bg-surface/55 p-3">
        <div class="text-[11px] text-ink-subtle">当前 ClipCursor 范围</div>
        <div class="mt-1 font-mono text-[17px] font-semibold tabular-nums {isLiveClipped ? 'text-danger' : 'text-ok'}">
          {snapshot ? (isLiveClipped ? fmtSize(snapshot.clipRect) : '全屏自由') : '待读取'}
        </div>
        <div class="mt-0.5 truncate font-mono text-[10.5px] text-ink-subtle tabular-nums">
          {#if snapshot}
            {isLiveClipped
              ? fmtRect(snapshot.clipRect)
              : `光标 (${snapshot.cursorX}, ${snapshot.cursorY}) · ${snapshot.sampledAt}`}
          {:else}
            Per-Monitor V2 物理像素
          {/if}
        </div>
      </div>

      <div class="rounded-xl border border-border bg-surface/55 p-3">
        <div class="text-[11px] text-ink-subtle">虚拟桌面总尺寸</div>
        <div class="mt-1 font-mono text-[17px] font-semibold text-ink tabular-nums">
          {snapshot ? fmtSize(snapshot.virtualRect) : '—'}
        </div>
        <div class="mt-0.5 truncate font-mono text-[10.5px] text-ink-subtle tabular-nums">
          {snapshot
            ? `${snapshot.monitors.length} 块显示器 · ${fmtRect(snapshot.virtualRect)}`
            : '自动适配多屏负坐标'}
        </div>
      </div>

      <div class="rounded-xl border border-border bg-surface/55 p-3">
        <div class="text-[11px] text-ink-subtle">全局紧急解锁热键</div>
        <div
          class="mt-1 truncate font-mono text-[14px] font-semibold {status?.hotkeyActive
            ? 'text-accent'
            : status?.hotkeyError
              ? 'text-warn'
              : 'text-ink-muted'}"
        >
          {status?.hotkeyActive
            ? status.hotkeyLabel
            : status?.hotkeyError
              ? '热键冲突'
              : '未启用'}
        </div>
        <div class="mt-0.5 truncate text-[10.5px] text-ink-subtle">
          {status?.hotkeyActive
            ? '鼠标出不去时按键秒抓凶+解锁'
            : status?.hotkeyError
              ? '请下方切换另一组快捷键'
              : '标准 RegisterHotKey · 零键盘钩子'}
        </div>
      </div>

      <div class="rounded-xl border border-border bg-surface/55 p-3">
        <div class="text-[11px] text-ink-subtle">历史捕获 / 解锁</div>
        <div class="mt-1 font-mono text-[17px] font-semibold text-ink tabular-nums">
          {events.length} <span class="text-[12px] font-normal text-ink-subtle">条 · 本次解锁 {status?.totalUnlocks ?? 0}</span>
        </div>
        <div class="mt-0.5 truncate text-[10.5px] text-ink-subtle">
          {#if events[0]?.suspectProcess}
            最近嫌疑：{events[0].suspectProcess}
          {:else}
            尚无异常锁定记录
          {/if}
        </div>
      </div>
    </div>

    <!-- Live multi-monitor SVG visualization -->
    <div class="rounded-xl border border-border bg-surface/50 p-3 space-y-2">
      <div class="flex flex-wrap items-center justify-between gap-2 text-[11.5px]">
        <div class="flex items-center gap-2 text-ink-muted">
          <Monitor size={13.5} class="text-accent" />
          <span class="font-medium text-ink">多屏物理坐标与锁定区域示意图</span>
          {#if previewEvent}
            <span class="rounded-full border border-danger/35 bg-danger/12 px-2 py-0.5 text-[10.5px] text-danger">
              回放 {previewEvent.timestamp} · {fmtSize(previewEvent.clipRect)}
              {previewEvent.suspectProcess ? `(${previewEvent.suspectProcess})` : ''}
            </span>
          {/if}
        </div>
        <div class="flex items-center gap-3 text-[10.5px] text-ink-subtle">
          {#if previewEvent}
            <button
              type="button"
              onclick={() => (selectedEventId = null)}
              class="rounded border border-border bg-panel px-2 py-0.5 text-[10.5px] text-ink hover:border-border-strong cursor-pointer"
            >
              回到实时状态
            </button>
          {/if}
          <span class="inline-flex items-center gap-1">
            <span class="inline-block h-2 w-2 rounded-xs border border-accent bg-accent/20"></span>主屏
          </span>
          <span class="inline-flex items-center gap-1 text-danger">
            <span class="inline-block h-2 w-2 rounded-xs border border-dashed border-danger bg-danger/25"></span>锁定框
          </span>
          <span class="inline-flex items-center gap-1">
            <span class="inline-block h-2 w-2 rounded-full bg-ok"></span>光标
          </span>
        </div>
      </div>

      <svg
        viewBox="0 0 {MAP_W} {MAP_H}"
        class="h-44 w-full select-none rounded-lg border border-border/60 bg-panel/60"
        role="img"
        aria-label="多屏虚拟桌面与 ClipCursor 锁定区域图"
      >
        {#if mapGeom.virtBox}
          <rect
            x={mapGeom.virtBox.x}
            y={mapGeom.virtBox.y}
            width={mapGeom.virtBox.w}
            height={mapGeom.virtBox.h}
            fill="none"
            stroke="var(--line-border-strong)"
            stroke-width="1"
            stroke-dasharray="4 4"
            opacity="0.85"
          />
        {/if}

        {#each mapGeom.monitors as m (m.deviceName)}
          <rect
            x={m.x}
            y={m.y}
            width={m.w}
            height={m.h}
            rx="4"
            fill={m.isPrimary
              ? 'color-mix(in srgb, var(--accent-main) 11%, var(--bg-surface))'
              : 'var(--bg-surface)'}
            stroke={m.isPrimary ? 'var(--accent-main)' : 'var(--line-border-strong)'}
            stroke-width={m.isPrimary ? '1.5' : '1.1'}
          />
          {#if m.w >= 54 && m.h >= 28}
            <text
              x={m.x + 7}
              y={m.y + 12}
              text-anchor="start"
              class="fill-ink font-mono text-[8.5px] font-semibold"
              opacity="0.88"
            >
              {m.deviceName}{m.isPrimary ? ' ★' : ''}
            </text>
            {#if m.h >= 38}
              <text
                x={m.x + 7}
                y={m.y + 22}
                text-anchor="start"
                class="fill-ink-subtle font-mono text-[7.5px]"
              >
                {m.monitor.width}×{m.monitor.height}
              </text>
            {/if}
          {/if}
        {/each}

        {#if mapGeom.clipBox}
          <rect
            x={mapGeom.clipBox.x}
            y={mapGeom.clipBox.y}
            width={mapGeom.clipBox.w}
            height={mapGeom.clipBox.h}
            rx="2"
            fill="color-mix(in srgb, var(--status-danger) 22%, transparent)"
            stroke="var(--status-danger)"
            stroke-width="1.8"
            stroke-dasharray="4 2"
          />
          <text
            x={mapGeom.clipBox.x + mapGeom.clipBox.w / 2}
            y={Math.max(11, mapGeom.clipBox.y - 5)}
            text-anchor="middle"
            class="fill-danger font-mono text-[8.5px] font-bold"
          >
            CLIP {mapGeom.clipBox.raw.width}×{mapGeom.clipBox.raw.height}
          </text>
        {/if}

        {#if mapGeom.cursorPt}
          <circle
            cx={mapGeom.cursorPt.x}
            cy={mapGeom.cursorPt.y}
            r="3.8"
            fill={mapGeom.clipBox ? 'var(--status-danger)' : 'var(--status-ok)'}
            stroke="var(--bg-solid)"
            stroke-width="1.5"
          />
        {/if}
      </svg>
    </div>

    <!-- Policy Controls -->
    {#if cfg}
      <div class="grid gap-3 md:grid-cols-2 rounded-xl border border-border bg-surface/45 p-3.5">
        <!-- Left: Emergency Global Hotkey -->
        <div class="space-y-2.5">
          <div class="flex items-center justify-between gap-2">
            <div class="flex items-center gap-1.5 text-[12.5px] font-medium text-ink">
              <Keyboard size={14} class="text-accent" />
              <span>全局紧急解锁热键</span>
            </div>
            <button
              type="button"
              onclick={() =>
                void savePatch(
                  { hotkeyEnabled: !cfg.hotkeyEnabled },
                  cfg.hotkeyEnabled ? '已注销全局解锁热键' : '已启用全局紧急解锁热键',
                )}
              disabled={saving}
              class="rounded-md px-2.5 py-1 text-[11px] font-medium cursor-pointer {cfg.hotkeyEnabled
                ? 'bg-accent text-white'
                : 'border border-border bg-panel text-ink-muted hover:text-ink'}"
            >
              {cfg.hotkeyEnabled ? '已启用' : '点击启用'}
            </button>
          </div>
          <p class="text-[11px] text-ink-subtle leading-relaxed">
            鼠标被框在中间够不到托盘时，直接按键即可<strong>先抓真凶窗口再解除锁定</strong>（即使未开启后台蹲守也能用）。
          </p>
          <div class="flex flex-wrap gap-1.5">
            {#each HOTKEY_OPTIONS as opt (opt.id)}
              <button
                type="button"
                onclick={() => void savePatch({ hotkeyPreset: opt.id, hotkeyEnabled: true })}
                disabled={saving}
                class="rounded-md px-2.5 py-1 font-mono text-[11px] cursor-pointer {cfg.hotkeyPreset === opt.id
                  ? 'border border-accent bg-accent-soft text-accent font-semibold'
                  : 'border border-border bg-panel text-ink-muted hover:text-ink'}"
              >
                {opt.label}{opt.badge ? ` · ${opt.badge}` : ''}
              </button>
            {/each}
          </div>
          {#if status?.hotkeyError}
            <p class="text-[11px] text-warn">{status.hotkeyError}</p>
          {/if}
        </div>

        <!-- Right: Auto Unlock Mode -->
        <div class="space-y-2.5">
          <div class="flex items-center justify-between gap-2">
            <div class="flex items-center gap-1.5 text-[12.5px] font-medium text-ink">
              <Zap size={14} class="text-warn" />
              <span>检测到锁定时自动解锁</span>
            </div>
            <button
              type="button"
              onclick={() =>
                void savePatch(
                  { autoUnlock: !cfg.autoUnlock, enabled: !cfg.autoUnlock ? true : cfg.enabled },
                  cfg.autoUnlock
                    ? '已切回「仅记录抓凶，不自动解锁」'
                    : '已开启自动解锁（并同步开启后台蹲守）',
                )}
              disabled={saving}
              class="rounded-md px-2.5 py-1 text-[11px] font-medium cursor-pointer {cfg.autoUnlock
                ? 'bg-warn text-black'
                : 'border border-border bg-panel text-ink-muted hover:text-ink'}"
            >
              {cfg.autoUnlock ? '自动解锁中' : '仅抓凶记录'}
            </button>
          </div>
          <p class="text-[11px] text-ink-subtle leading-relaxed">
            建议开启：先记录完整嫌疑窗口快照，持续超过延迟后自动调用 <code class="font-mono text-[10.5px]">ClipCursor(NULL)</code> 释放。
          </p>
          <div class="flex flex-wrap items-center gap-3 text-[11.5px] text-ink-muted">
            <label class="inline-flex items-center gap-1.5 cursor-pointer">
              <input
                type="checkbox"
                checked={cfg.ignoreFullscreenForeground}
                onchange={(e) =>
                  void savePatch({
                    ignoreFullscreenForeground: (e.currentTarget as HTMLInputElement).checked,
                  })}
                class="accent-accent cursor-pointer"
              />
              <span>放行全屏前台窗口（防打扰游戏）</span>
            </label>
            <label class="inline-flex items-center gap-1.5 cursor-pointer">
              <input
                type="checkbox"
                checked={cfg.beepOnUnlock}
                onchange={(e) =>
                  void savePatch({
                    beepOnUnlock: (e.currentTarget as HTMLInputElement).checked,
                  })}
                class="accent-accent cursor-pointer"
              />
              <Volume2 size={12} />
              <span>解锁提示音</span>
            </label>
          </div>
        </div>

        {#if !isSimple || cfg.autoUnlock}
          <div class="space-y-1.5 border-t border-border/60 pt-2.5">
            <div class="text-[11px] font-medium text-ink">后台检测间隔（正常未锁定时仅微秒级读取）</div>
            <div class="flex flex-wrap gap-1">
              {#each POLL_OPTIONS as p (p.v)}
                <button
                  type="button"
                  onclick={() => void savePatch({ pollIntervalMs: p.v })}
                  disabled={saving}
                  class="rounded-md px-2 py-1 text-[11px] cursor-pointer {cfg.pollIntervalMs === p.v
                    ? 'bg-accent text-white font-medium'
                    : 'border border-border bg-panel text-ink-muted hover:text-ink'}"
                >
                  {p.label}
                </button>
              {/each}
            </div>
          </div>

          <div class="space-y-1.5 border-t border-border/60 pt-2.5">
            <div class="text-[11px] font-medium text-ink">自动解锁延迟（避免打断瞬间拖拽）</div>
            <div class="flex flex-wrap gap-1">
              {#each DELAY_OPTIONS as d (d.v)}
                <button
                  type="button"
                  onclick={() => void savePatch({ autoUnlockDelayMs: d.v })}
                  disabled={saving}
                  class="rounded-md px-2 py-1 text-[11px] cursor-pointer {cfg.autoUnlockDelayMs === d.v
                    ? 'bg-accent text-white font-medium'
                    : 'border border-border bg-panel text-ink-muted hover:text-ink'}"
                >
                  {d.label}
                </button>
              {/each}
            </div>
          </div>
        {/if}
      </div>

      <!-- Whitelist collapsible -->
      <div class="rounded-lg border border-border bg-surface/35">
        <button
          type="button"
          onclick={() => (showWhitelist = !showWhitelist)}
          class="flex w-full items-center justify-between px-3 py-2 text-[12px] font-medium text-ink-muted hover:text-ink cursor-pointer"
        >
          <span class="inline-flex items-center gap-1.5">
            {#if showWhitelist}
              <ChevronDown size={13.5} />
            {:else}
              <ChevronRight size={13.5} />
            {/if}
            <ShieldCheck size={13.5} class="text-ok" />
            <span>自动解锁白名单（{cfg.whitelist.length} 个进程 · 默认空以免漏抓真凶）</span>
          </span>
          <span class="text-[11px] text-ink-subtle">白名单仅跳过自动解锁，仍记录日志</span>
        </button>
        {#if showWhitelist}
          <div class="border-t border-border/60 p-3 space-y-2.5">
            <div class="flex flex-wrap gap-2">
              <input
                bind:value={wlDraft}
                onkeydown={(e) => {
                  if (e.key === 'Enter') void addWhitelist(wlDraft);
                }}
                placeholder="输入进程名（如 mstsc.exe、game.exe）"
                class="min-w-52 flex-1 rounded-lg border border-border bg-panel px-2.5 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent"
              />
              <button
                type="button"
                onclick={() => void addWhitelist(wlDraft)}
                class="inline-flex items-center gap-1 rounded-lg bg-accent px-3 py-1.5 text-[12px] font-medium text-white hover:opacity-90 cursor-pointer"
              >
                <Plus size={13} />
                <span>添加</span>
              </button>
            </div>
            {#if cfg.whitelist.length === 0}
              <p class="text-[11.5px] text-ink-subtle">
                当前白名单为空。后续揪出元凶后，若确认是合法游戏或主动使用的远程工具，可直接从下方日志一键加白名单。
              </p>
            {:else}
              <div class="flex flex-wrap gap-1.5">
                {#each cfg.whitelist as name (name)}
                  <span class="inline-flex items-center gap-1 rounded-full border border-border bg-panel px-2.5 py-0.5 font-mono text-[11px] text-ink">
                    <span>{name}</span>
                    <button
                      type="button"
                      onclick={() => void removeWhitelist(name)}
                      class="rounded-full p-0.5 text-ink-subtle hover:text-danger cursor-pointer"
                      aria-label="移除 {name}"
                    >
                      <X size={11} />
                    </button>
                  </span>
                {/each}
              </div>
            {/if}
          </div>
        {/if}
      </div>
    {/if}

    <!-- Honest OS boundary note -->
    <div class="rounded-lg border border-border/70 bg-surface/25">
      <button
        type="button"
        onclick={() => (showBoundary = !showBoundary)}
        class="flex w-full items-center gap-1.5 px-3 py-1.5 text-[11px] text-ink-subtle hover:text-ink cursor-pointer"
      >
        {#if showBoundary}
          <ChevronDown size={12.5} />
        {:else}
          <ChevronRight size={12.5} />
        {/if}
        <Shield size={12} />
        <span>工作原理与 Windows 权限边界说明（零钩子 / 零驱动）</span>
      </button>
      {#if showBoundary}
        <div class="border-t border-border/60 px-3 py-2 text-[11px] leading-relaxed text-ink-subtle space-y-1">
          <p>• Windows 内核不直接暴露“是谁调用了 <code class="font-mono">ClipCursor</code>”的 API，因此本工具在不注入 DLL、不装内核驱动的前提下，通过比对 <strong>锁定矩形 vs 全桌面顶层窗口（含隐藏/Cloaked）、客户区、前台子控件、GetGUIThreadInfo 鼠标捕获窗口与前台焦点窗口</strong> 来定位最可能的进程。</p>
          <p>• 如果某软件不是用 <code class="font-mono">ClipCursor</code>，而是挂载底层鼠标钩子（<code class="font-mono">WH_MOUSE_LL</code>）强行改写坐标，此处会显示「全屏自由」，请使用下方「进程特征扫描」排查带钩子的远程桌面/截图/外设程序。</p>
          <p>• 导出或复制报告时，路径中的 <code class="font-mono">C:\Users\&lt;用户名&gt;\</code> 会自动脱敏为 <code class="font-mono">%USERPROFILE%\</code>。</p>
        </div>
      {/if}
    </div>
  </div>

  <!-- Captured Events / Culprit Log -->
  <div class="rounded-xl border border-border bg-panel p-4 space-y-3">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div>
        <h3 class="text-[14px] font-semibold text-ink">
          鼠标锁定捕获日志（真凶时间线）
        </h3>
        <p class="text-[11.5px] text-ink-subtle">
          持久保存在本地 SQLite，8 秒内相同矩形与嫌疑会自动合并计数；点击任意一条可在上方多屏图回放锁定框位置。
        </p>
      </div>
      <div class="flex items-center gap-1.5">
        {#if events.length > 0}
          <button
            type="button"
            onclick={() => void copyAllEvents()}
            class="inline-flex items-center gap-1 rounded-lg border border-border bg-surface px-2.5 py-1.5 text-[11.5px] text-ink-muted hover:text-ink cursor-pointer"
          >
            <Copy size={12.5} />
            <span>复制脱敏报告</span>
          </button>
          <button
            type="button"
            onclick={() => void clearEvents()}
            class="inline-flex items-center gap-1 rounded-lg border border-border bg-surface px-2.5 py-1.5 text-[11.5px] text-ink-muted hover:text-danger cursor-pointer"
          >
            <Trash2 size={12.5} />
            <span>清空</span>
          </button>
        {/if}
      </div>
    </div>

    {#if events.length === 0}
      <div class="rounded-xl border border-dashed border-border bg-surface/35 px-4 py-8 text-center space-y-1.5">
        <MousePointer size={22} class="mx-auto text-ink-subtle opacity-60" />
        <div class="text-[13px] font-medium text-ink-muted">暂未捕获到鼠标范围锁定事件</div>
        <p class="mx-auto max-w-md text-[11.5px] text-ink-subtle">
          建议打开上方的<strong>「开启后台蹲守」</strong>与<strong>「全局紧急解锁热键」</strong>；下次鼠标再被框住时，不用 <kbd class="font-mono">Alt+Tab</kbd>，WinDeck 会自动记录嫌疑窗口与进程。
        </p>
      </div>
    {:else}
      <div class="space-y-2">
        {#each events as ev (ev.id)}
          {@const km = kindMeta(ev.kind, ev.unlocked)}
          {@const cm = confMeta(ev.suspectConfidence)}
          {@const isSelected = selectedEventId === ev.id}
          {@const isOpen = !!expandedEvents[ev.id]}
          {@const killKey = ev.suspectPid && ev.suspectProcess ? `${ev.suspectPid}:${ev.suspectProcess}` : ''}
          <div
            class="rounded-xl border transition-colors {isSelected
              ? 'border-accent bg-accent-soft/35'
              : 'border-border bg-surface/40'}"
          >
            <div class="flex flex-wrap items-center justify-between gap-2 p-3">
              <div class="min-w-0 flex-1 space-y-1">
                <div class="flex flex-wrap items-center gap-1.5 text-[11.5px]">
                  <span class="font-mono text-ink-subtle tabular-nums">{ev.timestamp}</span>
                  <span class="rounded-full border px-2 py-0.5 text-[10.5px] font-medium {km.cls}">
                    {km.label}
                  </span>
                  <span class="rounded border border-border bg-panel px-1.5 py-0.5 font-mono text-[11px] font-semibold text-ink tabular-nums">
                    {fmtSize(ev.clipRect)}
                  </span>
                  {#if ev.repeatCount > 1}
                    <span class="rounded bg-danger/15 px-1.5 py-0.5 font-mono text-[10.5px] font-semibold text-danger">
                      ×{ev.repeatCount}
                    </span>
                  {/if}
                  {#if ev.durationMs !== null}
                    <span class="text-[10.5px] text-ink-subtle tabular-nums">
                      持续 {formatDuration(ev.durationMs)}
                    </span>
                  {/if}
                  {#if ev.suspectProcess}
                    <span class="inline-flex items-center gap-1 rounded border px-1.5 py-0.5 font-mono text-[11px] font-semibold {cm.cls}">
                      {ev.suspectProcess}{ev.suspectPid ? ` (${ev.suspectPid})` : ''} · {cm.label}
                    </span>
                  {:else}
                    <span class="rounded border border-border bg-panel px-1.5 py-0.5 text-[10.5px] text-ink-subtle">
                      未匹配明确窗口
                    </span>
                  {/if}
                </div>
                <div class="truncate font-mono text-[11px] text-ink-subtle">
                  {fmtRect(ev.clipRect)} · 光标 ({ev.cursorX}, {ev.cursorY})
                  {#if ev.foreground}
                    · 前台 {ev.foreground.processName}{ev.foreground.title ? `「${ev.foreground.title}」` : ''}
                  {/if}
                </div>
              </div>

              <div class="flex flex-wrap items-center gap-1 shrink-0">
                <button
                  type="button"
                  onclick={() => (selectedEventId = isSelected ? null : ev.id)}
                  class="rounded-md border px-2 py-1 text-[11px] cursor-pointer {isSelected
                    ? 'border-accent bg-accent text-white'
                    : 'border-border bg-panel text-ink-muted hover:text-ink'}"
                >
                  {isSelected ? '取消高亮' : '地图回放'}
                </button>
                <button
                  type="button"
                  onclick={() => void copyText(buildSanitizedReport(ev), '单条脱敏报告')}
                  class="rounded-md border border-border bg-panel p-1.5 text-ink-muted hover:text-ink cursor-pointer"
                  title="复制该条脱敏报告"
                >
                  <Copy size={12} />
                </button>
                {#if ev.suspectProcess && !ev.suspectProcess.toLowerCase().includes('windeck')}
                  <button
                    type="button"
                    onclick={() => void addWhitelist(ev.suspectProcess!)}
                    class="rounded-md border border-border bg-panel px-2 py-1 text-[11px] text-ink-muted hover:text-ok cursor-pointer"
                    title="加入自动解锁白名单"
                  >
                    加白名单
                  </button>
                {/if}
                {#if ev.suspectPid && ev.suspectProcess && !ev.suspectProcess.toLowerCase().includes('windeck') && !ev.suspectProcess.toLowerCase().includes('explorer')}
                  <button
                    type="button"
                    onclick={() => void terminateSuspect(ev.suspectPid!, ev.suspectProcess!)}
                    class="rounded-md border px-2 py-1 text-[11px] cursor-pointer {confirmKillKey === killKey
                      ? 'border-danger bg-danger text-white font-semibold'
                      : 'border-border bg-panel text-ink-muted hover:text-danger'}"
                    title="两步确认后结束该 PID 进程"
                  >
                    {confirmKillKey === killKey ? '确认结束?' : '结束进程'}
                  </button>
                {/if}
                <button
                  type="button"
                  onclick={() => toggleExpand(ev.id)}
                  class="rounded-md border border-border bg-panel p-1.5 text-ink-muted hover:text-ink cursor-pointer"
                  aria-label="展开详情"
                >
                  {#if isOpen}
                    <ChevronDown size={12.5} />
                  {:else}
                    <ChevronRight size={12.5} />
                  {/if}
                </button>
              </div>
            </div>

            {#if isOpen}
              <div class="border-t border-border/60 px-3 py-2.5 text-[11px] space-y-2 bg-panel/45 rounded-b-xl">
                <div class="grid gap-1.5">
                  {#if ev.foreground}
                    <div class="rounded-lg border border-border/70 bg-surface/50 px-2.5 py-1.5">
                      <span class="font-semibold text-accent">[前台焦点]</span>
                      <span class="ml-1.5 font-mono text-ink">{ev.foreground.processName}</span>
                      <span class="text-ink-subtle"> (PID {ev.foreground.pid} · {ev.foreground.className || '—'})</span>
                      <span class="ml-1.5 font-mono text-ink-subtle">{fmtRect(ev.foreground.windowRect)} [{fmtSize(ev.foreground.windowRect)}]</span>
                      {#if ev.foreground.title}
                        <span class="ml-1.5 text-ink-muted">「{ev.foreground.title}」</span>
                      {/if}
                    </div>
                  {/if}
                  {#if ev.captureWindow}
                    <div class="rounded-lg border border-warn/35 bg-warn/8 px-2.5 py-1.5">
                      <span class="font-semibold text-warn">[鼠标捕获 Capture]</span>
                      <span class="ml-1.5 font-mono text-ink">{ev.captureWindow.processName}</span>
                      <span class="text-ink-subtle"> (PID {ev.captureWindow.pid} · {ev.captureWindow.className || '—'})</span>
                      <span class="ml-1.5 font-mono text-ink-subtle">{fmtRect(ev.captureWindow.windowRect)}</span>
                    </div>
                  {/if}
                  {#if ev.underCursor}
                    <div class="rounded-lg border border-border/70 bg-surface/50 px-2.5 py-1.5">
                      <span class="font-semibold text-ink-muted">[光标正下方]</span>
                      <span class="ml-1.5 font-mono text-ink">{ev.underCursor.processName}</span>
                      <span class="text-ink-subtle"> (PID {ev.underCursor.pid} · {ev.underCursor.className || '—'})</span>
                      <span class="ml-1.5 font-mono text-ink-subtle">{fmtSize(ev.underCursor.windowRect)}</span>
                    </div>
                  {/if}
                </div>

                {#if ev.matchedWindows.length > 0}
                  <div class="space-y-1">
                    <div class="text-[10.5px] font-semibold text-ink-subtle uppercase tracking-wider">
                      矩形 / 尺寸匹配窗口（{ev.matchedWindows.length}）
                    </div>
                    {#each ev.matchedWindows as mw (mw.hwnd)}
                      <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border/70 bg-surface/40 px-2.5 py-1.5 font-mono text-[10.5px]">
                        <div class="min-w-0 flex-1 space-y-0.5">
                          <div class="flex flex-wrap items-center gap-1.5">
                            <span class="rounded bg-danger/12 px-1.5 py-0.5 text-danger font-sans text-[10px] font-medium">
                              {matchKindLabel(mw.matchKind)} · {mw.score}
                            </span>
                            <span class="font-semibold text-ink">{mw.processName}</span>
                            <span class="text-ink-subtle">PID {mw.pid}</span>
                            <span class="inline-flex items-center gap-0.5 text-ink-subtle font-sans">
                              {#if mw.visible && !mw.cloaked}
                                <Eye size={10.5} /> 可见
                              {:else if mw.cloaked}
                                <EyeOff size={10.5} /> Cloaked
                              {:else}
                                <EyeOff size={10.5} /> 隐藏
                              {/if}
                            </span>
                            {#if mw.isChild}
                              <span class="rounded bg-surface px-1 text-[9.5px] text-ink-muted font-sans">子窗口</span>
                            {/if}
                          </div>
                          <div class="truncate text-ink-subtle">
                            cls={mw.className || '—'} · rect={fmtRect(mw.windowRect)} [{fmtSize(mw.windowRect)}]
                            {#if mw.clientRect}
                              · client={fmtSize(mw.clientRect)}
                            {/if}
                            {#if mw.title}
                              · 「{mw.title}」
                            {/if}
                          </div>
                          {#if mw.exePath}
                            <div class="truncate text-[10px] text-ink-subtle opacity-80">{mw.exePath}</div>
                          {/if}
                        </div>
                      </div>
                    {/each}
                  </div>
                {:else}
                  <div class="text-ink-subtle">无顶层或前台子窗口与该锁定矩形直接吻合（常见于程序在全屏/大窗口内部计算出的虚拟子矩形）。</div>
                {/if}
              </div>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </div>

  <!-- On-Demand Tools Grid: Window Size Scanner + Binary Marker Scanner -->
  <div class="grid gap-4 lg:grid-cols-2">
    <!-- 1. Latent Window Size Scanner -->
    <div class="rounded-xl border border-border bg-panel p-4 space-y-3">
      <div>
        <h3 class="text-[13.5px] font-semibold text-ink">潜伏窗口尺寸快查（含隐藏窗口）</h3>
        <p class="mt-0.5 text-[11.5px] text-ink-subtle">
          无需等复现，立即搜出当前桌面上接近指定物理尺寸（如 <code class="font-mono">1280×720</code>）或居中的窗口。
        </p>
      </div>

      <div class="flex flex-wrap gap-1">
        {#each SIZE_PRESETS as sp (sp.label)}
          <button
            type="button"
            onclick={() => void runSizeScan(sp.w, sp.h, sp.tol)}
            disabled={sizeScanning || !appStore.inTauri}
            class="rounded-md border border-border bg-surface px-2 py-1 font-mono text-[11px] text-ink-muted hover:border-accent hover:text-ink cursor-pointer"
          >
            {sp.label}
          </button>
        {/each}
      </div>

      <div class="flex flex-wrap items-center gap-2 text-[11.5px]">
        <input
          type="number"
          bind:value={scanW}
          min="0"
          max="15360"
          class="w-20 rounded-lg border border-border bg-surface px-2 py-1 font-mono text-ink outline-none focus:border-accent"
          aria-label="目标宽度"
        />
        <span class="text-ink-subtle">×</span>
        <input
          type="number"
          bind:value={scanH}
          min="0"
          max="8640"
          class="w-20 rounded-lg border border-border bg-surface px-2 py-1 font-mono text-ink outline-none focus:border-accent"
          aria-label="目标高度"
        />
        <span class="text-ink-subtle">±</span>
        <input
          type="number"
          bind:value={scanTol}
          min="0"
          max="400"
          class="w-16 rounded-lg border border-border bg-surface px-2 py-1 font-mono text-ink outline-none focus:border-accent"
          aria-label="误差像素"
        />
        <label class="inline-flex items-center gap-1 text-ink-muted cursor-pointer">
          <input type="checkbox" bind:checked={scanIncludeHidden} class="accent-accent" />
          <span>含隐藏</span>
        </label>
        <button
          type="button"
          onclick={() => void runSizeScan()}
          disabled={sizeScanning || !appStore.inTauri}
          class="ml-auto inline-flex items-center gap-1 rounded-lg bg-accent px-3 py-1.5 text-[11.5px] font-medium text-white hover:opacity-90 disabled:opacity-50 cursor-pointer"
        >
          <Search size={12.5} />
          <span>{sizeScanning ? '扫描中…' : '立即扫描'}</span>
        </button>
      </div>

      {#if sizeHits !== null}
        {#if sizeHits.length === 0}
          <div class="rounded-lg border border-border bg-surface/40 px-3 py-4 text-center text-[11.5px] text-ink-subtle">
            未发现匹配当前条件的顶层窗口。
          </div>
        {:else}
          <div class="max-h-64 overflow-y-auto space-y-1.5 pr-0.5">
            {#each sizeHits as w (w.hwnd)}
              <div class="rounded-lg border border-border/80 bg-surface/45 px-2.5 py-2 text-[11px]">
                <div class="flex items-center justify-between gap-2">
                  <span class="truncate font-mono font-semibold text-ink">
                    {w.processName} <span class="font-normal text-ink-subtle">(PID {w.pid})</span>
                  </span>
                  <span class="shrink-0 rounded border border-border bg-panel px-1.5 py-0.5 font-mono text-[10px] text-ink-muted">
                    {fmtSize(w.windowRect)} · {w.visible ? (w.cloaked ? 'Cloaked' : '可见') : '隐藏'}
                  </span>
                </div>
                <div class="mt-0.5 truncate font-mono text-[10.5px] text-ink-subtle">
                  {w.className || '—'} · {fmtRect(w.windowRect)}{w.title ? ` · 「${w.title}」` : ''}
                </div>
              </div>
            {/each}
          </div>
        {/if}
      {/if}
    </div>

    <!-- 2. On-Demand Process Binary Marker Scanner -->
    <div class="rounded-xl border border-border bg-panel p-4 space-y-3">
      <div class="flex items-start justify-between gap-2">
        <div>
          <h3 class="text-[13.5px] font-semibold text-ink">嫌疑进程特征快扫（按需）</h3>
          <p class="mt-0.5 text-[11.5px] text-ink-subtle">
            只读检查运行中第三方程序是否包含 <code class="font-mono">ClipCursor</code> 或 <code class="font-mono">SetWindowsHookEx</code> 引用。
          </p>
        </div>
        <button
          type="button"
          onclick={() => void runBinaryScan()}
          disabled={binScanning || !appStore.inTauri}
          class="shrink-0 inline-flex items-center gap-1 rounded-lg border border-border bg-surface px-3 py-1.5 text-[11.5px] font-medium text-ink hover:border-accent disabled:opacity-50 cursor-pointer"
        >
          <Search size={12.5} />
          <span>{binScanning ? '扫描中…' : '开始扫描'}</span>
        </button>
      </div>

      {#if binSuspects === null}
        <div class="rounded-lg border border-dashed border-border bg-surface/30 px-3 py-6 text-center text-[11.5px] text-ink-subtle">
          仅在你点击「开始扫描」时运行，绝不后台自动扫盘。<br />
          <span class="text-[10.5px] opacity-80">注：Chrome / Firefox / Electron 网页调用 PointerLock 也可触发光标锁定。</span>
        </div>
      {:else if binSuspects.length === 0}
        <div class="rounded-lg border border-border bg-surface/40 px-3 py-4 text-center text-[11.5px] text-ink-subtle">
          未在可读非系统进程中命中相关特征。
        </div>
      {:else}
        <div class="max-h-64 overflow-y-auto space-y-1.5 pr-0.5">
          {#each binSuspects as s (s.processName)}
            <div class="rounded-lg border border-border/80 bg-surface/45 px-2.5 py-2 text-[11px]">
              <div class="flex flex-wrap items-center justify-between gap-1.5">
                <div class="font-mono font-semibold text-ink">
                  {s.processName}{#if s.instanceCount > 1}<span class="ml-1 text-[10px] font-normal text-ink-subtle">×{s.instanceCount}</span>{/if}
                </div>
                <div class="flex items-center gap-1">
                  {#if s.hasClipCursor}
                    <span class="rounded border border-danger/35 bg-danger/12 px-1.5 py-0.5 font-mono text-[9.5px] font-semibold text-danger">
                      ClipCursor
                    </span>
                  {/if}
                  {#if s.hasWindowsHook}
                    <span class="rounded border border-warn/35 bg-warn/12 px-1.5 py-0.5 font-mono text-[9.5px] text-warn">
                      Hook
                    </span>
                  {/if}
                </div>
              </div>
              <div class="mt-0.5 text-[10.5px] text-ink-subtle">{s.category}</div>
              {#if s.matchedDlls.length > 0}
                <div class="mt-0.5 truncate font-mono text-[10px] text-ink-subtle opacity-80">
                  DLL: {s.matchedDlls.join(', ')}
                </div>
              {/if}
            </div>
          {/each}
        </div>
      {/if}
    </div>
  </div>
</div>
