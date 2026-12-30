<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import {
    Bluetooth,
    ExternalLink,
    Eye,
    Keyboard,
    Layers,
    Mic,
    Monitor,
    MonitorOff,
    Moon,
    Power,
    RefreshCw,
    RotateCcw,
    ScanEye,
    Smartphone,
    Sun,
    Volume2,
    VolumeX,
  } from 'lucide-svelte';
  import ModeToggle from '../components/ModeToggle.svelte';
  import MirrorPanel from '../components/panels/MirrorPanel.svelte';
  import { hasMirrorReceiver } from '../lib/mirror-build';
  import BluetoothPanel from '../components/panels/BluetoothPanel.svelte';
  import DisplayLayoutMap from '../components/panels/DisplayLayoutMap.svelte';
  import DisplayPresetsPanel from '../components/panels/DisplayPresetsPanel.svelte';
  import DisplaySelfTestPanels from '../components/panels/DisplaySelfTestPanels.svelte';
  import { api, formatApiError } from '../lib/api';
  import { appStore } from '../lib/stores/app.svelte';
  import type {
    AudioAppSession,
    AudioDeviceInfo,
    DisplayAudioSnapshot,
    DisplayLayoutPreset,
    MonitorInfo,
  } from '../lib/types';

  let dispData = $state<DisplayAudioSnapshot | null>(null);
  let loading = $state(false);
  let activeTab = $state<'main' | 'mirror' | 'bluetooth' | 'screentest' | 'keyboard'>('main');
  let selectedKey = $state<string | null>(null);
  let identifying = $state(false);
  let identifyTimer: ReturnType<typeof setTimeout> | null = null;
  let selectedModes = $state<Record<string, string>>({});
  let brightDraft = $state<Record<string, number>>({});
  let contrastDraft = $state<Record<string, number>>({});

  // 15-second auto-revert confirmation after changing resolution / refresh rate (anti-black-screen guard!)
  let revertPending = $state(false);
  let revertAuditId = $state<string | null>(null);
  let revertLabel = $state('');
  let revertSecs = $state(15);
  let revertTimer: ReturnType<typeof setInterval> | null = null;
  let viewDisposed = false;

  function stopLocalRevertInterval() {
    if (revertTimer) {
      clearInterval(revertTimer);
      revertTimer = null;
    }
  }

  function clearRevertTimer() {
    stopLocalRevertInterval();
    revertPending = false;
    revertAuditId = null;
  }

  async function keepDisplayChange() {
    clearRevertTimer();
    try {
      const confirmed = await api.confirmDisplayChange();
      if (confirmed) {
        appStore.pushToast('ok', '已保留新的屏幕布局与显示设置');
      } else {
        await refresh();
        appStore.pushToast('info', '显示更改已超时自动还原或无需再次确认');
      }
    } catch (err) {
      appStore.pushToast('error', `确认显示设置失败：${formatApiError(err)}`);
      await refresh();
    }
  }

  function startRevertCountdown(auditId: string | null, label: string, initialSecs = 15) {
    clearRevertTimer();
    revertPending = true;
    revertAuditId = auditId;
    revertLabel = label;
    revertSecs = Math.max(1, Math.min(15, Math.ceil(initialSecs)));
    revertTimer = setInterval(() => {
      if (revertSecs <= 1) {
        const id = revertAuditId;
        clearRevertTimer();
        void confirmRevertDisplay(id, true);
      } else {
        revertSecs -= 1;
      }
    }, 1000);
  }

  async function confirmRevertDisplay(auditId: string | null, auto = false) {
    clearRevertTimer();
    try {
      if (auditId) {
        try {
          await api.rollbackAudit(auditId);
        } catch (rbErr) {
          const reverted = await api.revertDisplayChange().catch(() => false);
          if (!reverted) throw rbErr;
        }
      } else {
        await api.revertDisplayChange();
      }
      await Promise.all([refresh(), appStore.refreshAudits()]);
      appStore.pushToast('info', auto ? '超时未确认，已自动恢复原多屏布局与显示设置' : '已立即恢复原多屏布局与显示设置');
    } catch (err) {
      appStore.pushToast('error', `自动恢复失败：${formatApiError(err)}`);
    }
  }

  $effect(() => {
    void appStore.tabRequestNonce;
    const req = appStore.consumeTabFor('display');
    if ((hasMirrorReceiver && req === 'mirror') || req === 'screentest' || req === 'keyboard' || req === 'bluetooth' || req === 'main') {
      activeTab = req;
    }
  });

  onDestroy(() => {
    viewDisposed = true;
    // Do NOT confirm or disarm the Rust backend 15s watchdog on unmount/tab-switch:
    // stop only the local UI interval and warn so the backend still auto-reverts on timeout.
    const hadPending = revertPending;
    stopLocalRevertInterval();
    if (hadPending) {
      appStore.pushToast('warn', '显示布局更改尚未确认，后端 15 秒安全守护将在超时后自动还原原布局');
    }
    if (identifyTimer) clearTimeout(identifyTimer);
  });

  let isSimple = $derived(appStore.settings.uiMode === 'simple');
  let activeMonitorsCount = $derived(
    dispData ? dispData.monitors.filter((m) => m.attached).length : 0,
  );
  let disabledMonitorsCount = $derived(
    dispData ? dispData.monitors.filter((m) => !m.attached).length : 0,
  );

  const topologyOptions = [
    { id: 'internal', title: '仅电脑主屏', desc: '只点亮 1 号主屏幕，最省显卡资源' },
    { id: 'extend', title: '扩展拼接（多屏）', desc: '把多个屏幕拼成更大的桌面工作区' },
    { id: 'clone', title: '复制同步', desc: '所有屏幕显示一模一样的画面' },
    { id: 'external', title: '仅第二屏幕', desc: '适合远程连接时只开虚拟屏、关本地屏' },
  ];

  async function refresh() {
    if (!appStore.inTauri) return;
    loading = true;
    try {
      const snap = await api.getDisplayAudioSnapshot();
      dispData = snap;
      const modes: Record<string, string> = {};
      const br: Record<string, number> = {};
      const ct: Record<string, number> = {};
      for (const m of snap.monitors) {
        const k = m.monitorKey || m.deviceName;
        modes[k] = `${m.width}x${m.height}@${m.refreshHz}`;
        if (m.brightness !== null) br[k] = m.brightness;
        if (m.contrast !== null) ct[k] = m.contrast;
      }
      selectedModes = modes;
      brightDraft = br;
      contrastDraft = ct;
      if (!selectedKey || !snap.monitors.some((m) => m.monitorKey === selectedKey)) {
        const primary = snap.monitors.find((m) => m.attached && m.isPrimary) ?? snap.monitors[0];
        selectedKey = primary?.monitorKey ?? null;
      }
    } catch (err) {
      appStore.pushToast('error', `读取显示与音频状态失败：${formatApiError(err)}`);
    } finally {
      loading = false;
    }
  }

  async function setTopology(mode: string, title: string) {
    appStore.busyLabel = `正在切换多屏模式为「${title}」…`;
    try {
      const res = await api.executeAction('display.topology.set', { mode });
      setTimeout(() => void refresh(), 700);
      if (res.status === 'success' && res.rollbackAvailable && res.auditId) {
        startRevertCountdown(res.auditId, `多屏投影「${title}」`);
      } else {
        appStore.pushToast('ok', `已切换为「${title}」`);
      }
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function identifyMonitors(target?: MonitorInfo) {
    if (!appStore.inTauri) return;
    try {
      const durationMs = 3200;
      const flashed = await api.identifyMonitors(target?.monitorKey, durationMs);
      identifying = true;
      if (identifyTimer) clearTimeout(identifyTimer);
      identifyTimer = setTimeout(() => {
        identifying = false;
      }, durationMs);
      if (target) {
        selectedKey = target.monitorKey;
        appStore.pushToast('info', `已在「#${target.displayNumber} ${target.friendlyName}」中央显示标识（3 秒后自动隐藏）`);
      } else {
        appStore.pushToast('info', `已在 ${flashed} 块活跃屏幕左下角弹出数字标识（3 秒后自动隐藏）`);
      }
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  async function toggleMonitor(m: MonitorInfo, enable: boolean) {
    appStore.busyLabel = `${enable ? '正在开启' : '正在关闭'}显示器「${m.friendlyName}」…`;
    try {
      const res = await api.executeAction('display.monitor.toggle', {
        monitorKey: m.monitorKey,
        deviceName: m.deviceName,
        enabled: enable,
      });
      await new Promise((r) => setTimeout(r, 350));
      await refresh();
      if (res.status === 'success' && res.rollbackAvailable && res.auditId) {
        startRevertCountdown(
          res.auditId,
          `${enable ? '开启' : '关闭'}「${m.friendlyName}」`,
        );
      } else {
        appStore.pushToast('ok', res.message);
      }
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function applyMonitorMode(m: MonitorInfo, setPrimary: boolean) {
    const k = m.monitorKey || m.deviceName;
    const key = selectedModes[k] ?? `${m.width}x${m.height}@${m.refreshHz}`;
    const match = key.match(/^(\d+)x(\d+)@(\d+)$/);
    if (!match) return;
    const width = Number(match[1]);
    const height = Number(match[2]);
    const refreshHz = Number(match[3]);
    appStore.busyLabel = `正在调整「${m.friendlyName}」…`;
    try {
      const res = await api.executeAction('display.mode.set', {
        deviceName: m.deviceName,
        width,
        height,
        refreshHz,
        setPrimary,
      });
      await refresh();
      if (res.status === 'success' && res.rollbackAvailable && res.auditId) {
        startRevertCountdown(
          res.auditId,
          setPrimary
            ? `设「${m.friendlyName}」为主屏（${width}×${height} @ ${refreshHz}Hz）`
            : `${m.friendlyName} → ${width}×${height} @ ${refreshHz}Hz`,
        );
      } else {
        appStore.pushToast('ok', `${res.message}（可在审计页一键还原）`);
      }
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function applyDdc(m: MonitorInfo, brightness?: number, contrast?: number) {
    try {
      await api.executeAction('display.ddc.set', {
        deviceName: m.deviceName,
        brightness: brightness ?? null,
        contrast: contrast ?? null,
        prevBrightness: m.brightness,
        prevContrast: m.contrast,
      });
      appStore.pushToast('ok', `已调节「${m.friendlyName}」硬件画面参数`);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  async function saveCurrentPreset(name: string): Promise<boolean> {
    try {
      const res = await api.executeAction('display.preset.save', { name });
      await refresh();
      appStore.pushToast('ok', res.message);
      return true;
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
      return false;
    }
  }

  async function saveSubsetPreset(
    name: string,
    selectedKeys: string[],
    primaryKey: string | null,
  ): Promise<boolean> {
    try {
      const res = await api.executeAction('display.preset.save', {
        name,
        selectedKeys,
        primaryKey,
      });
      await refresh();
      appStore.pushToast('ok', res.message);
      return true;
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
      return false;
    }
  }

  async function overwritePreset(p: DisplayLayoutPreset) {
    try {
      const res = await api.executeAction('display.preset.save', {
        overwriteId: p.id,
        name: p.name,
      });
      await refresh();
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  async function renamePreset(p: DisplayLayoutPreset, newName: string): Promise<boolean> {
    try {
      const res = await api.executeAction('display.preset.save', {
        overwriteId: p.id,
        name: newName,
        renameOnly: true,
      });
      await refresh();
      appStore.pushToast('ok', res.message);
      return true;
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
      return false;
    }
  }

  async function applyPreset(p: DisplayLayoutPreset) {
    appStore.busyLabel = `正在切换至布局存档「${p.name}」…`;
    try {
      const res = await api.executeAction('display.preset.apply', { id: p.id });
      await new Promise((r) => setTimeout(r, 400));
      await refresh();
      if (res.status === 'success' && res.rollbackAvailable && res.auditId) {
        startRevertCountdown(res.auditId, `布局存档「${p.name}」`);
        const skipped = (res.after as { skipped?: string[] } | undefined)?.skipped;
        if (skipped && skipped.length > 0) {
          appStore.pushToast('warn', res.message);
        }
      } else {
        appStore.pushToast('ok', res.message);
      }
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function deletePreset(p: DisplayLayoutPreset) {
    try {
      await api.executeAction('display.preset.delete', { id: p.id });
      await refresh();
      appStore.pushToast('ok', `已删除布局存档「${p.name}」（可在审计页撤销）`);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  async function toggleNightLight(next: boolean) {
    try {
      const res = await api.executeAction('display.night_light.set', { enabled: next });
      await refresh();
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  async function setDefaultAudio(dev: AudioDeviceInfo, list: AudioDeviceInfo[]) {
    const prev = list.find((d) => d.isDefault)?.id ?? '';
    try {
      const res = await api.executeAction('audio.device.set_default', {
        id: dev.id,
        name: dev.name,
        prevId: prev,
      });
      await refresh();
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  async function setDeviceVol(dev: AudioDeviceInfo, volumePct?: number, muted?: boolean) {
    try {
      await api.executeAction('audio.device.volume.set', {
        id: dev.id,
        volumePct: volumePct ?? null,
        muted: muted ?? null,
      });
      if (volumePct !== undefined) dev.volumePct = volumePct;
      if (muted !== undefined) dev.muted = muted;
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  async function setAppVol(s: AudioAppSession, volumePct?: number, muted?: boolean) {
    try {
      await api.executeAction('audio.app.volume.set', {
        sessionKey: s.sessionKey,
        volumePct: volumePct ?? null,
        muted: muted ?? null,
      });
      if (volumePct !== undefined) s.volumePct = volumePct;
      if (muted !== undefined) s.muted = muted;
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  async function setAppRoute(s: AudioAppSession, targetDeviceId: string) {
    if (!dispData) return;
    const clean = targetDeviceId.trim();
    const devName = clean
      ? (dispData.audioOutputs.find((d) => d.id === clean)?.name ?? '指定设备')
      : '跟随系统默认';
    try {
      const res = await api.executeAction('audio.app.route.set', {
        pid: s.pid,
        appName: s.displayName,
        deviceId: clean || null,
        deviceName: devName,
        prevDeviceId: s.routedDeviceId ?? null,
      });
      appStore.pushToast('ok', res.message);
      api.invalidateCache('display:');
      await Promise.all([refresh(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
      await refresh();
    }
  }

  async function resetAllAppRoutes() {
    try {
      const res = await api.executeAction('audio.app.route.reset_all', {});
      appStore.pushToast('ok', res.message);
      api.invalidateCache('display:');
      await Promise.all([refresh(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  let routedAppCount = $derived(
    (dispData?.appSessions ?? []).filter((s) => !s.isSystemSounds && !!s.routedDeviceId).length,
  );

  onMount(() => {
    void refresh();
    if (appStore.inTauri) {
      void api
        .getPendingDisplayChangeSecs()
        .then((rem) => {
          if (!viewDisposed && typeof rem === 'number' && rem > 0 && !revertPending) {
            startRevertCountdown(null, '未确认的显示布局更改', rem);
          }
        })
        .catch(() => {});
    }
  });
  $effect(() => {
    appStore.visibleTab = activeTab;
    return () => { appStore.visibleTab = null; };
  });
</script>

<div class="mx-auto {isSimple ? 'max-w-5xl space-y-4' : 'max-w-6xl space-y-5'}">
  <!-- Header -->
  {#if !appStore.isFocusedDetail || activeTab === 'main'}
  <section class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-panel px-5 py-3.5">
    <div class="space-y-0.5">
      {#if isSimple}
        <h2 class="text-[15.5px] font-semibold text-ink">
          {#if dispData}
            当前亮屏 <span class="font-mono text-accent">{activeMonitorsCount}</span> 块{#if disabledMonitorsCount > 0}（另有 <span class="font-mono text-warn">{disabledMonitorsCount}</span> 块已关闭）{/if} · <span class="font-mono text-accent">{dispData.audioOutputs.length}</span> 个播放设备
          {:else}
            正在检测显示器与声音设备…
          {/if}
        </h2>
        <p class="text-[12px] text-ink-subtle">
          一键弹出屏幕编号「标识」、把多屏开关和相对位置存成存档随时切换（如游戏单屏 / 日常全屏），还能调亮度与单软件音量。
        </p>
      {:else}
        <h2 class="text-[15px] font-semibold text-ink">显示与音频 · 专业模式（CCD / GDI / DDC-CI / WASAPI）</h2>
        <p class="text-[12px] text-ink-subtle">
          显示 CCD 硬件路径、EDID 型号、输出接口、Source/Target ID、坐标偏移、DDC/CI 对比度与 WASAPI 端点 ID。
        </p>
      {/if}
    </div>
    <div class="flex flex-wrap items-center gap-2">
      {#if !appStore.isFocusedDetail}
        <ModeToggle />
      {/if}
      <button type="button" onclick={() => { api.invalidateCache('display:'); void refresh(); }} disabled={loading || !appStore.inTauri} class="flex items-center gap-1.5 rounded-lg border border-border bg-panel-alt px-2.5 py-1.5 text-[12px] font-medium text-ink-muted hover:text-ink cursor-pointer">
        <RefreshCw size={13.5} class={loading ? 'animate-spin' : ''} /><span>刷新</span>
      </button>
    </div>
  </section>
  {/if}

  <!-- Sub-tabs (hidden in focused Hub drill-down mode) -->
  {#if !appStore.isFocusedDetail}
  <section class="flex flex-wrap gap-2">
    {#each [
      { id: 'main', label: isSimple ? '屏幕与声音控制' : '显示 / DDC / WASAPI' },
      ...(hasMirrorReceiver ? [{ id: 'mirror', label: 'iPhone 镜像' }] : []),
      { id: 'bluetooth', label: isSimple ? '外设电量（蓝牙/2.4G）' : '外设电量 · 蓝牙/2.4G' },
      { id: 'screentest', label: isSimple ? '屏幕坏点 / 漏光检测' : '显示器纯色自检' },
      { id: 'keyboard', label: isSimple ? '键盘按键测试' : '键盘触发与无冲测试' },
    ] as t}
      <button
        type="button"
        onclick={() => (activeTab = t.id as typeof activeTab)}
        class="flex items-center gap-1.5 rounded-xl border px-3.5 py-2 text-[12.5px] font-medium transition-colors cursor-pointer {activeTab === t.id
          ? 'border-accent bg-accent-soft text-ink'
          : 'border-border bg-panel text-ink-muted hover:text-ink'}"
      >
        {#if t.id === 'keyboard'}<Keyboard size={14} class={activeTab === t.id ? 'text-accent' : ''} />
        {:else if t.id === 'mirror'}<Smartphone size={14} class={activeTab === t.id ? 'text-accent' : ''} />
        {:else if t.id === 'bluetooth'}<Bluetooth size={14} class={activeTab === t.id ? 'text-accent' : ''} />
        {:else}<Monitor size={14} class={activeTab === t.id ? 'text-accent' : ''} />{/if}
        <span>{t.label}</span>
      </button>
    {/each}
  </section>
  {/if}

  {#if activeTab === 'mirror'}
    <MirrorPanel />
  {:else if activeTab === 'bluetooth'}
    <BluetoothPanel {isSimple} />
  {:else if activeTab === 'screentest'}
    <DisplaySelfTestPanels mode="screentest" />
  {:else if activeTab === 'keyboard'}
    <DisplaySelfTestPanels mode="keyboard" />
  {:else if !dispData}
    <div class="rounded-xl border border-border bg-panel py-14 text-center text-[13px] text-ink-subtle">正在读取显示器与音频接口…</div>
  {:else}
    <!-- 1. Visual 2D Multi-Monitor Layout Map + "标识" Button -->
    <DisplayLayoutMap
      monitors={dispData.monitors}
      {selectedKey}
      {isSimple}
      busy={!!appStore.busyLabel}
      {identifying}
      onSelect={(key) => (selectedKey = key)}
      onIdentifyAll={() => void identifyMonitors()}
      onIdentifyOne={(m) => void identifyMonitors(m)}
      onToggleMonitor={(m, enable) => void toggleMonitor(m, enable)}
      onSetPrimary={(m) => void applyMonitorMode(m, true)}
      onOpenWindowsDisplay={() => void appStore.openNativeTool('display_settings', 'Windows 显示设置')}
    />

    <!-- 2. Saved Display Layout Archives (Save / Subset Builder / One-Click Switch) -->
    <DisplayPresetsPanel
      monitors={dispData.monitors}
      presets={dispData.presets}
      {isSimple}
      busy={!!appStore.busyLabel}
      onSaveCurrent={saveCurrentPreset}
      onSaveSubset={saveSubsetPreset}
      onOverwritePreset={overwritePreset}
      onRenamePreset={renamePreset}
      onApplyPreset={applyPreset}
      onDeletePreset={deletePreset}
    />

    <!-- 3. Connected Monitors Detail Cards (Resolution, Refresh, On/Off, DDC/CI Brightness) -->
    <section class="rounded-xl border border-border bg-panel p-5 space-y-3.5">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <Monitor size={16} class="text-accent" />
          <h3 class="text-[14.5px] font-semibold text-ink">每块显示器详细调节</h3>
          <span class="text-[11.5px] text-ink-subtle">编号与上方示意图及「标识」浮层一致</span>
        </div>
        <button
          type="button"
          onclick={() => void identifyMonitors()}
          disabled={activeMonitorsCount === 0}
          class="inline-flex items-center gap-1 rounded-lg border border-border bg-panel-alt px-2.5 py-1 text-[11.5px] font-medium text-ink hover:border-accent/60 hover:text-accent cursor-pointer"
        >
          <ScanEye size={12.5} /><span>全部标识</span>
        </button>
      </div>

      <div class="grid grid-cols-1 gap-3 md:grid-cols-2">
        {#each dispData.monitors as m (m.monitorKey || m.deviceName)}
          {@const mk = m.monitorKey || m.deviceName}
          {@const isSelected = selectedKey === m.monitorKey}
          <!-- svelte-ignore a11y_click_events_have_key_events -->
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div
            onclick={() => (selectedKey = m.monitorKey)}
            class="rounded-xl border p-4 space-y-3 transition-colors {!m.attached
              ? isSelected
                ? 'border-accent/70 border-dashed bg-surface/80'
                : 'border-dashed border-border bg-surface/45 opacity-80'
              : isSelected
                ? 'border-accent ring-1 ring-accent/35 bg-accent-soft/35'
                : m.isPrimary
                  ? 'border-purple-500/40 bg-purple-500/8'
                  : 'border-border bg-panel-alt'}"
          >
            <div class="flex items-start justify-between gap-2">
              <div class="flex min-w-0 items-start gap-2.5">
                <span
                  class="mt-0.5 inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-lg font-mono text-[14px] font-bold {m.attached
                    ? m.isPrimary
                      ? 'bg-purple-600 text-white shadow-xs'
                      : 'border border-sky-400/35 bg-sky-500/18 text-sky-300'
                    : 'border border-dashed border-border-strong bg-panel text-ink-subtle text-[11px]'}"
                  title={m.attached ? `屏幕编号 #${m.displayNumber}` : '当前已关闭输出'}
                >
                  {m.attached ? m.displayNumber : '关'}
                </span>
                <div class="min-w-0">
                  <div class="flex flex-wrap items-center gap-1.5">
                    <span class="truncate text-[14px] font-semibold text-ink">{m.friendlyName}</span>
                    {#if m.attached && m.isPrimary}
                      <span class="rounded-full bg-purple-600 px-2 py-0.5 text-[10px] font-semibold text-white">主屏</span>
                    {/if}
                    {#if !m.attached}
                      <span class="rounded-full bg-warn/15 px-2 py-0.5 text-[10px] font-medium text-warn">已关闭</span>
                    {/if}
                    {#if m.outputTech}
                      <span class="rounded bg-surface px-1.5 py-0.5 font-mono text-[10px] text-ink-muted border border-border">
                        {m.outputTech}
                      </span>
                    {/if}
                    {#if m.rotation > 0 && m.attached}
                      <span class="rounded bg-surface px-1.5 py-0.5 font-mono text-[10px] text-ink-subtle border border-border">
                        旋转 {m.rotation}°
                      </span>
                    {/if}
                    {#if m.cloneGroup !== null && m.attached}
                      <span class="rounded-full bg-amber-500/15 px-2 py-0.5 text-[10px] text-amber-300">复制组 {m.cloneGroup}</span>
                    {/if}
                    {#if m.isVirtual}
                      <span class="rounded-full bg-warn/15 px-2 py-0.5 text-[10px] font-medium text-warn">远程虚拟屏</span>
                    {/if}
                  </div>
                  <div class="mt-0.5 text-[11.5px] text-ink-subtle {isSimple ? '' : 'font-mono'}">
                    {#if !m.attached}
                      {#if isSimple}
                        已连接但暂停输出画面{#if m.preferredWidth > 0} · 推荐 {m.preferredWidth}×{m.preferredHeight}{/if}
                      {:else}
                        OFF · {m.adapterName || 'GPU'} · tgt={m.targetId} {#if m.preferredWidth > 0}· pref {m.preferredWidth}×{m.preferredHeight}{/if}
                      {/if}
                    {:else if isSimple}
                      当前画面：{m.width} × {m.height}，刷新率 {m.refreshHz} Hz
                    {:else}
                      {m.deviceName} · {m.adapterName} · ({m.posX}, {m.posY}) · src={m.sourceId}/tgt={m.targetId}
                    {/if}
                  </div>
                  {#if !isSimple && m.monitorDevicePath}
                    <div class="mt-0.5 truncate font-mono text-[10px] text-ink-subtle/80" title={m.monitorDevicePath}>
                      {m.monitorDevicePath}
                    </div>
                  {/if}
                </div>
              </div>

              <div class="flex shrink-0 flex-wrap items-center justify-end gap-1.5">
                {#if m.attached}
                  <button
                    type="button"
                    onclick={(e) => { e.stopPropagation(); void identifyMonitors(m); }}
                    class="rounded-lg border border-border bg-panel p-1.5 text-ink-muted hover:border-accent hover:text-accent cursor-pointer"
                    title={`在这块屏幕（#${m.displayNumber}）正中央单独弹出标识`}
                  >
                    <Eye size={13} />
                  </button>
                  {#if !m.isPrimary}
                    <button
                      type="button"
                      onclick={(e) => { e.stopPropagation(); void applyMonitorMode(m, true); }}
                      disabled={!!appStore.busyLabel}
                      class="rounded-lg border border-border bg-panel px-2 py-1 text-[11px] font-medium text-ink hover:border-purple-400 hover:text-purple-300 cursor-pointer"
                    >
                      设为主屏
                    </button>
                  {/if}
                  <button
                    type="button"
                    onclick={(e) => { e.stopPropagation(); void toggleMonitor(m, false); }}
                    disabled={!!appStore.busyLabel || activeMonitorsCount <= 1}
                    class="inline-flex items-center gap-1 rounded-lg border border-border bg-panel px-2 py-1 text-[11px] font-medium text-ink-muted hover:border-danger/60 hover:text-danger disabled:opacity-40 disabled:cursor-not-allowed cursor-pointer"
                    title={activeMonitorsCount <= 1 ? '至少保留 1 块活跃屏幕' : '关闭此屏幕（记住当前位置）'}
                  >
                    <MonitorOff size={11.5} /><span>关闭</span>
                  </button>
                {:else}
                  <button
                    type="button"
                    onclick={(e) => { e.stopPropagation(); void toggleMonitor(m, true); }}
                    disabled={!!appStore.busyLabel}
                    class="inline-flex items-center gap-1 rounded-lg bg-emerald-500/20 border border-emerald-500/45 px-2.5 py-1 text-[11.5px] font-semibold text-emerald-300 hover:bg-emerald-500/30 cursor-pointer"
                  >
                    <Power size={12} /><span>开启此屏</span>
                  </button>
                {/if}
              </div>
            </div>

            {#if m.attached && m.availableModes.length > 0}
              <div class="flex items-center gap-2 text-[12px]">
                <select
                  aria-label={`${m.friendlyName} 分辨率与刷新率`}
                  bind:value={selectedModes[mk]}
                  class="min-w-0 flex-1 rounded-lg border border-border bg-panel px-2.5 py-1.5 text-ink outline-none"
                >
                  {#each m.availableModes as opt}
                    <option value={`${opt.width}x${opt.height}@${opt.refreshHz}`}>
                      {opt.width} × {opt.height} · {opt.refreshHz} Hz
                    </option>
                  {/each}
                </select>
                <button
                  type="button"
                  onclick={(e) => { e.stopPropagation(); void applyMonitorMode(m, false); }}
                  disabled={!!appStore.busyLabel}
                  class="shrink-0 rounded-lg bg-accent px-3 py-1.5 text-[12px] font-medium text-accent-ink cursor-pointer"
                >
                  应用
                </button>
              </div>
            {/if}

            {#if m.attached && m.ddcSupported}
              <div class="space-y-2 border-t border-border/70 pt-2.5 text-[12px]">
                {#if m.brightness !== null}
                  <div class="flex items-center gap-2.5">
                    <Sun size={14} class="shrink-0 text-warn" />
                    <span class="w-12 shrink-0 text-ink-muted">亮度</span>
                    <input
                      type="range"
                      min={m.brightnessMin}
                      max={m.brightnessMax}
                      bind:value={brightDraft[mk]}
                      onchange={() => void applyDdc(m, brightDraft[mk], undefined)}
                      class="flex-1 accent-accent"
                    />
                    <span class="w-9 text-right font-mono text-[11.5px] text-ink">{brightDraft[mk]}%</span>
                  </div>
                {/if}
                {#if !isSimple && m.contrast !== null}
                  <div class="flex items-center gap-2.5">
                    <span class="w-4 shrink-0"></span>
                    <span class="w-12 shrink-0 text-ink-muted">对比度</span>
                    <input
                      type="range"
                      min={m.contrastMin}
                      max={m.contrastMax}
                      bind:value={contrastDraft[mk]}
                      onchange={() => void applyDdc(m, undefined, contrastDraft[mk])}
                      class="flex-1 accent-accent"
                    />
                    <span class="w-9 text-right font-mono text-[11.5px] text-ink">{contrastDraft[mk]}%</span>
                  </div>
                {/if}
              </div>
            {:else if m.attached && !m.isVirtual && !isSimple}
              <div class="text-[11px] text-ink-subtle">该显示器未响应 DDC/CI（如需软件调亮度请在显示器物理菜单开启 DDC/CI）。</div>
            {/if}
          </div>
        {/each}
      </div>
    </section>

    <!-- 4. Quick Win+P Topology & Night Light -->
    <div class="grid grid-cols-1 gap-4 lg:grid-cols-3">
      <section class="rounded-xl border border-border bg-panel p-5 space-y-3 lg:col-span-2">
        <div class="flex items-center gap-2">
          <Layers size={16} class="text-accent" />
          <h3 class="text-[14.5px] font-semibold text-ink">系统快捷投影（等效 Win+P）</h3>
        </div>
        <div class="grid grid-cols-2 gap-2.5 sm:grid-cols-4">
          {#each topologyOptions as opt}
            <button
              type="button"
              onclick={() => void setTopology(opt.id, opt.title)}
              disabled={!!appStore.busyLabel}
              class="rounded-xl border border-border bg-panel-alt p-3 text-left transition-colors hover:border-accent/50 cursor-pointer"
            >
              <div class="text-[12.5px] font-semibold text-ink">{opt.title}</div>
              <div class="mt-1 text-[11px] leading-relaxed text-ink-subtle">{opt.desc}</div>
            </button>
          {/each}
        </div>
      </section>

      <section class="flex flex-col justify-between rounded-xl border border-border bg-panel p-5 space-y-3">
        <div class="flex items-start justify-between gap-3">
          <div class="space-y-0.5">
            <div class="flex items-center gap-1.5 text-[14px] font-semibold text-ink">
              <Moon size={15} class="text-accent" /><span>护眼夜间模式</span>
            </div>
            <p class="text-[11.5px] text-ink-subtle">调暖屏幕色温、减少蓝光，晚上看屏不刺眼。</p>
          </div>
          <button
            type="button"
            role="switch"
            aria-checked={!!dispData.nightLightEnabled}
            aria-label="切换护眼夜间模式"
            onclick={() => void toggleNightLight(!dispData!.nightLightEnabled)}
            class="relative mt-0.5 inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors cursor-pointer {dispData.nightLightEnabled ? 'bg-accent' : 'bg-border-strong'}"
          >
            <span class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform {dispData.nightLightEnabled ? 'translate-x-5.5' : 'translate-x-0.5'}"></span>
          </button>
        </div>
        <div class="space-y-1.5 border-t border-border pt-2.5">
          <div class="text-[11px] text-ink-subtle">{dispData.hdrHint}</div>
          <button
            type="button"
            onclick={() => void appStore.openNativeTool('display_settings', 'Windows 显示设置')}
            class="inline-flex items-center gap-1 text-[11.5px] font-medium text-accent hover:underline cursor-pointer"
          >
            <span>打开系统 HDR / 缩放设置</span><ExternalLink size={11} />
          </button>
        </div>
      </section>
    </div>

    <!-- 3. Audio Output & Input Devices -->
    <div class="grid grid-cols-1 gap-4 lg:grid-cols-2">
      <section class="rounded-xl border border-border bg-panel p-5 space-y-3">
        <div class="flex items-center gap-2">
          <Volume2 size={16} class="text-accent" />
          <h3 class="text-[14.5px] font-semibold text-ink">声音输出（音箱 / 耳机）</h3>
        </div>
        <div class="space-y-2.5">
          {#each dispData.audioOutputs as dev (dev.id)}
            <div class="rounded-xl border p-3 space-y-2 {dev.isDefault ? 'border-accent bg-accent-soft/60' : 'border-border bg-panel-alt'}">
              <div class="flex items-center justify-between gap-2">
                <span class="truncate text-[13px] font-semibold text-ink" title={dev.name}>{dev.name}</span>
                {#if dev.isDefault}
                  <span class="shrink-0 rounded-full bg-accent px-2 py-0.5 text-[10px] font-semibold text-accent-ink">正在使用</span>
                {:else}
                  <button type="button" onclick={() => void setDefaultAudio(dev, dispData!.audioOutputs)} class="shrink-0 rounded-md border border-border bg-panel px-2.5 py-0.5 text-[11px] font-medium text-ink hover:border-accent hover:text-accent cursor-pointer">
                    设为默认
                  </button>
                {/if}
              </div>
              <div class="flex items-center gap-2.5">
                <button type="button" onclick={() => void setDeviceVol(dev, undefined, !dev.muted)} class="text-ink-muted hover:text-ink cursor-pointer" title={dev.muted ? '取消静音' : '静音'}>
                  {#if dev.muted}<VolumeX size={15} class="text-danger" />{:else}<Volume2 size={15} />{/if}
                </button>
                <input
                  type="range"
                  min="0"
                  max="100"
                  value={dev.volumePct}
                  oninput={(e) => { dev.volumePct = Number(e.currentTarget.value); }}
                  onchange={(e) => void setDeviceVol(dev, Number(e.currentTarget.value), undefined)}
                  class="flex-1 accent-accent"
                />
                <span class="w-9 text-right font-mono text-[11.5px] text-ink">{dev.muted ? '静音' : `${dev.volumePct}%`}</span>
              </div>
              {#if !isSimple}
                <div class="truncate font-mono text-[10px] text-ink-subtle">{dev.id}</div>
              {/if}
            </div>
          {/each}
        </div>
      </section>

      <section class="rounded-xl border border-border bg-panel p-5 space-y-3">
        <div class="flex items-center gap-2">
          <Mic size={16} class="text-accent" />
          <h3 class="text-[14.5px] font-semibold text-ink">麦克风输入</h3>
        </div>
        {#if dispData.audioInputs.length === 0}
          <div class="py-8 text-center text-[12.5px] text-ink-subtle">未检测到活跃的麦克风设备。</div>
        {:else}
          <div class="space-y-2.5">
            {#each dispData.audioInputs as dev (dev.id)}
              <div class="rounded-xl border p-3 space-y-2 {dev.isDefault ? 'border-accent bg-accent-soft/60' : 'border-border bg-panel-alt'}">
                <div class="flex items-center justify-between gap-2">
                  <span class="truncate text-[13px] font-semibold text-ink" title={dev.name}>{dev.name}</span>
                  {#if dev.isDefault}
                    <span class="shrink-0 rounded-full bg-accent px-2 py-0.5 text-[10px] font-semibold text-accent-ink">正在使用</span>
                  {:else}
                    <button type="button" onclick={() => void setDefaultAudio(dev, dispData!.audioInputs)} class="shrink-0 rounded-md border border-border bg-panel px-2.5 py-0.5 text-[11px] font-medium text-ink hover:border-accent hover:text-accent cursor-pointer">
                      设为默认
                    </button>
                  {/if}
                </div>
                <div class="flex items-center gap-2.5">
                  <button type="button" onclick={() => void setDeviceVol(dev, undefined, !dev.muted)} class="text-ink-muted hover:text-ink cursor-pointer">
                    {#if dev.muted}<VolumeX size={15} class="text-danger" />{:else}<Mic size={15} />{/if}
                  </button>
                  <input
                    type="range"
                    min="0"
                    max="100"
                    value={dev.volumePct}
                    oninput={(e) => { dev.volumePct = Number(e.currentTarget.value); }}
                    onchange={(e) => void setDeviceVol(dev, Number(e.currentTarget.value), undefined)}
                    class="flex-1 accent-accent"
                  />
                  <span class="w-9 text-right font-mono text-[11.5px] text-ink">{dev.muted ? '静音' : `${dev.volumePct}%`}</span>
                </div>
              </div>
            {/each}
          </div>
        {/if}
      </section>
    </div>

    <!-- 4. Per-App Volume Mixer & Output Routing -->
    <section class="rounded-xl border border-border bg-panel p-5 space-y-3">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div>
          <div class="flex flex-wrap items-center gap-2">
            <h3 class="text-[14.5px] font-semibold text-ink">单个软件音量与输出路由</h3>
            {#if routedAppCount > 0}
              <span class="rounded-full border border-accent/35 bg-accent-soft px-2 py-0.5 text-[10.5px] font-medium text-accent">
                {routedAppCount} 个已单独分流
              </span>
            {/if}
          </div>
          <p class="text-[11.5px] text-ink-subtle">
            独立调节音量/静音，并可将任意软件的声音单独切到耳机或音箱（跨全部活跃播放设备扫描，支持审计回滚）。
          </p>
        </div>
        <div class="flex items-center gap-2">
          {#if dispData.appRoutingSupported && dispData.audioOutputs.length > 1}
            <button
              type="button"
              onclick={() => void resetAllAppRoutes()}
              class="inline-flex items-center gap-1 rounded-lg border px-2.5 py-1 text-[11px] font-medium cursor-pointer {routedAppCount > 0
                ? 'border-accent/40 bg-accent-soft text-accent hover:opacity-90'
                : 'border-border bg-surface text-ink-muted hover:text-ink'}"
            >
              <RotateCcw size={11.5} />
              <span>全部恢复默认输出</span>
            </button>
          {/if}
          <button type="button" onclick={() => void appStore.openNativeTool('sound_settings', '旧版声音面板')} class="text-[11.5px] text-accent hover:underline cursor-pointer">旧版声音面板</button>
        </div>
      </div>
      {#if dispData.appSessions.length === 0}
        <div class="py-6 text-center text-[12.5px] text-ink-subtle">当前没有正在发声的应用程序（打开音乐/视频后点刷新即可看到）。</div>
      {:else}
        <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
          {#each dispData.appSessions as s (s.sessionKey)}
            <div class="rounded-xl border px-3.5 py-2.5 space-y-2 {s.routedDeviceId ? 'border-accent/45 bg-accent-soft/25' : 'border-border bg-panel-alt'}">
              <div class="flex items-center gap-3">
                <button type="button" onclick={() => void setAppVol(s, undefined, !s.muted)} class="shrink-0 text-ink-muted hover:text-ink cursor-pointer">
                  {#if s.muted}<VolumeX size={15} class="text-danger" />{:else}<Volume2 size={15} class="text-accent" />{/if}
                </button>
                <div class="w-32 shrink-0 min-w-0">
                  <div class="flex items-center gap-1.5">
                    <span class="truncate text-[12.5px] font-medium text-ink" title={s.displayName}>{s.displayName}</span>
                    {#if s.isActive && !s.isSystemSounds}
                      <span class="inline-block h-1.5 w-1.5 shrink-0 rounded-full bg-ok" title="正在播放"></span>
                    {/if}
                  </div>
                  {#if !isSimple && s.pid > 0}
                    <span class="block font-mono text-[10px] text-ink-subtle">PID {s.pid}</span>
                  {/if}
                </div>
                <input
                  type="range"
                  min="0"
                  max="100"
                  value={s.volumePct}
                  oninput={(e) => { s.volumePct = Number(e.currentTarget.value); }}
                  onchange={(e) => void setAppVol(s, Number(e.currentTarget.value), undefined)}
                  class="min-w-0 flex-1 accent-accent"
                />
                <span class="w-9 shrink-0 text-right font-mono text-[11px] text-ink">{s.muted ? '静音' : `${s.volumePct}%`}</span>
              </div>

              {#if !s.isSystemSounds && dispData.appRoutingSupported && dispData.audioOutputs.length > 0}
                <div class="flex items-center justify-between gap-2 border-t border-border/60 pt-1.5 text-[11px]">
                  <span class="shrink-0 text-ink-subtle">
                    输出设备{#if s.routedDeviceId}<span class="ml-1 rounded bg-accent/15 px-1 py-0.5 text-[9.5px] font-medium text-accent">已指定</span>{/if}
                  </span>
                  <select
                    value={s.routedDeviceId ?? ''}
                    onchange={(e) => void setAppRoute(s, (e.currentTarget as HTMLSelectElement).value)}
                    aria-label="为 {s.displayName} 选择输出设备"
                    class="min-w-0 max-w-[70%] flex-1 truncate rounded-md border border-border bg-panel px-2 py-1 text-[11px] text-ink outline-none focus:border-accent cursor-pointer"
                  >
                    <option value="">跟随系统默认{s.deviceName && !s.routedDeviceId ? `（当前: ${s.deviceName}）` : ''}</option>
                    {#each dispData.audioOutputs as dev (dev.id)}
                      <option value={dev.id}>{dev.name}{dev.isDefault ? ' [默认]' : ''}</option>
                    {/each}
                  </select>
                </div>
              {/if}
            </div>
          {/each}
        </div>
      {/if}
    </section>

    {#if isSimple}
      <div class="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-dashed border-border bg-surface/50 px-4 py-3 text-[12px] text-ink-subtle">
        <span>已自动隐藏 Win32 显示器设备路径、桌面坐标偏移、DDC/CI 对比度与音频设备底层 GUID。</span>
        <button type="button" onclick={() => void appStore.setUiMode('expert')} class="shrink-0 font-medium text-accent hover:underline cursor-pointer">
          需要时点此切换到专业模式 →
        </button>
      </div>
    {/if}
  {/if}
</div>

{#if revertPending}
  <div role="dialog" aria-modal="true" class="fixed inset-0 z-50 flex items-center justify-center bg-black/55 p-4 backdrop-blur-[2px]">
    <div class="w-full max-w-md rounded-xl border border-border-strong bg-panel p-5 shadow-2xl space-y-3">
      <h4 class="text-[15px] font-semibold text-ink">是否保留新的屏幕布局 / 显示设置？</h4>
      <p class="text-[12.5px] text-ink-muted leading-relaxed">
        已切换为 <strong>{revertLabel}</strong>。如果画面与屏幕位置显示正常请点击「保留更改」；为防止误关屏幕或黑屏，
        <strong class="font-mono text-warn">{revertSecs} 秒</strong> 后未确认将自动还原为切换前的多屏布局。
      </p>
      <div class="h-1.5 overflow-hidden rounded-full bg-border">
        <div class="h-full bg-warn transition-all duration-1000" style="width: {(revertSecs / 15) * 100}%"></div>
      </div>
      <div class="flex justify-end gap-2 pt-2">
        <button
          type="button"
          onclick={() => void confirmRevertDisplay(revertAuditId, false)}
          class="rounded-lg border border-border bg-surface px-3.5 py-1.5 text-[12.5px] text-ink hover:border-accent/50 cursor-pointer"
        >
          立即还原原布局
        </button>
        <button
          type="button"
          onclick={() => void keepDisplayChange()}
          class="rounded-lg bg-accent px-4 py-1.5 text-[12.5px] font-semibold text-accent-ink hover:brightness-110 cursor-pointer"
        >
          保留更改 ({revertSecs}s)
        </button>
      </div>
    </div>
  </div>
{/if}
