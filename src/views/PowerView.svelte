<script lang="ts">
  import { onMount } from 'svelte';
  import {
    Activity,
    AlertCircle,
    CheckCircle2,
    ChevronDown,
    ChevronRight,
    Coffee,
    Flame,
    Gauge,
    HardDrive,
    Info,
    Leaf,
    Monitor,
    Moon,
    MousePointerClick,
    Power,
    RefreshCw,
    Save,
    Shield,
    ShieldAlert,
    Sliders,
    Sparkles,
    Zap,
  } from 'lucide-svelte';
  import EcoQosPanel from '../components/panels/EcoQosPanel.svelte';
  import { api, formatApiError } from '../lib/api';
  import { formatBytes } from '../lib/format';
  import { appStore } from '../lib/stores/app.svelte';
  import type {
    KeepAwakeMode,
    PowerAcSettings,
    PowerPlanInfo,
    PowerStateSnapshot,
    WakeDeviceInfo,
  } from '../lib/types';

  let pwr = $state<PowerStateSnapshot | null>(null);
  let draft = $state<PowerAcSettings | null>(null);
  let loading = $state(false);
  let onlyArmedDevices = $state(false);
  let showSimpleWakeList = $state(false);
  let showAllSimpleWake = $state(false);
  let confirmDisableHiber = $state(false);
  let requestsText = $state<string | null>(null);
  let requestsElevated = $state(false);
  let ecoEl = $state<HTMLDivElement | null>(null);

  $effect(() => {
    void appStore.tabRequestNonce;
    const req = appStore.consumeTabFor('power');
    if (req === 'ecoqos') {
      queueMicrotask(() => ecoEl?.scrollIntoView({ behavior: 'smooth', block: 'start' }));
    }
  });

  let isSimple = $derived(appStore.settings.uiMode === 'simple');
  let fastStartupBlocked = $derived(
    !!pwr && !pwr.caps.hiberFilePresent && !pwr.caps.fastStartupEnabled
  );

  const timeoutPresets = [
    { secs: 0, label: '从不' },
    { secs: 60, label: '1 分钟' },
    { secs: 180, label: '3 分钟' },
    { secs: 300, label: '5 分钟' },
    { secs: 600, label: '10 分钟' },
    { secs: 900, label: '15 分钟' },
    { secs: 1200, label: '20 分钟' },
    { secs: 1800, label: '30 分钟' },
    { secs: 2700, label: '45 分钟' },
    { secs: 3600, label: '1 小时' },
    { secs: 7200, label: '2 小时' },
    { secs: 14400, label: '4 小时' },
  ];

  const simpleScenePresets = [
    {
      id: 'daily',
      label: '日常省心',
      hint: '10 分钟息屏 · 30 分钟睡眠',
      videoIdleSecs: 600,
      standbyIdleSecs: 1800,
      hibernateIdleSecs: null as number | null,
    },
    {
      id: 'work',
      label: '办公专注',
      hint: '15 分钟息屏 · 1 小时睡眠',
      videoIdleSecs: 900,
      standbyIdleSecs: 3600,
      hibernateIdleSecs: null as number | null,
    },
    {
      id: 'afk',
      label: '长时间挂机',
      hint: '15 分钟息屏 · 不自动睡眠/休眠',
      videoIdleSecs: 900,
      standbyIdleSecs: 0,
      hibernateIdleSecs: 0,
    },
    {
      id: 'always',
      label: '永不息屏睡眠',
      hint: '屏幕和电脑都不会自动休眠',
      videoIdleSecs: 0,
      standbyIdleSecs: 0,
      hibernateIdleSecs: 0,
    },
  ];

  const buttonActions = [
    { val: 0, label: '不采取任何操作' },
    { val: 1, label: '睡眠 (S3)' },
    { val: 2, label: '休眠 (S4)' },
    { val: 3, label: '关机' },
    { val: 4, label: '关闭显示器' },
  ];

  const simpleButtonActions = [
    { val: 3, label: '关机（默认）' },
    { val: 1, label: '进入睡眠' },
    { val: 2, label: '深度休眠' },
    { val: 4, label: '仅关闭屏幕' },
    { val: 0, label: '什么都不做（防误按）' },
  ];

  interface FriendlyPlanMeta {
    kind: 'balanced' | 'high' | 'saver' | 'ultimate' | 'custom';
    badge: string;
    badgeClass: string;
    desc: string;
  }

  function describePlan(plan: PowerPlanInfo): FriendlyPlanMeta {
    const g = plan.guid.toLowerCase();
    const n = plan.name.toLowerCase();
    if (plan.isUltimate || g.includes('e9a42b02') || plan.name.includes('卓越性能') || n.includes('ultimate')) {
      return {
        kind: 'ultimate',
        badge: '工作站级',
        badgeClass: 'bg-warn/15 text-warn',
        desc: '几乎关闭微省电延迟，功耗最高；日常和游戏体感差异很小。',
      };
    }
    if (g === '381b4222-f694-41f0-9685-ff5bb260df2e' || plan.name.includes('平衡') || n.includes('balanced')) {
      return {
        kind: 'balanced',
        badge: '最推荐',
        badgeClass: 'bg-ok/15 text-ok',
        desc: '忙时自动拉满性能，闲时自动降频省电。办公和游戏最稳妥，风扇更安静。',
      };
    }
    if (g === '8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c' || plan.name.includes('高性能') || n.includes('high performance')) {
      return {
        kind: 'high',
        badge: '更费电',
        badgeClass: 'bg-warn/15 text-warn',
        desc: '空闲时也尽量保持较高频率，响应略积极，但发热和风扇声音会大一些。',
      };
    }
    if (g === 'a1841308-3541-4fab-bc81-f71556f20b4a' || plan.name.includes('节能') || n.includes('power saver')) {
      return {
        kind: 'saver',
        badge: '静音省电',
        badgeClass: 'bg-accent-soft text-accent',
        desc: '适当压低性能、更快息屏与睡眠，适合挂机下载或想安静省电时用。',
      };
    }
    return {
      kind: 'custom',
      badge: '自定义',
      badgeClass: 'bg-surface text-ink-subtle ring-1 ring-border',
      desc: '系统或硬件软件自带的自定义电源策略，点击即可切换到该套规则。',
    };
  }

  function wakeDeviceTip(dev: WakeDeviceInfo): string {
    if (dev.category === '鼠标') return '容易因碰桌子误触亮屏，一般建议关闭';
    if (dev.category === '键盘') return '建议保留至少一个，方便按任意键唤醒电脑';
    if (dev.category === '网卡') return '若不需要手机/局域网远程开机，可关闭';
    return '系统或扩展接口设备，如频繁半夜自启可尝试关闭';
  }

  function formatTimeoutShort(secs: number): string {
    if (secs <= 0) return '从不';
    const mins = Math.round(secs / 60);
    if (mins < 60) return `${mins} 分钟`;
    const hours = Math.floor(mins / 60);
    const rem = mins % 60;
    return rem === 0 ? `${hours} 小时` : `${hours} 小时 ${rem} 分`;
  }

  function applySimplePreset(preset: (typeof simpleScenePresets)[number]) {
    if (!draft) return;
    draft = {
      ...draft,
      videoIdleSecs: preset.videoIdleSecs,
      standbyIdleSecs: preset.standbyIdleSecs,
      ...(preset.hibernateIdleSecs !== null
        ? { hibernateIdleSecs: preset.hibernateIdleSecs }
        : {}),
    };
  }

  function isPresetActive(preset: (typeof simpleScenePresets)[number]): boolean {
    if (!draft) return false;
    if (draft.videoIdleSecs !== preset.videoIdleSecs) return false;
    if (draft.standbyIdleSecs !== preset.standbyIdleSecs) return false;
    if (preset.hibernateIdleSecs !== null && draft.hibernateIdleSecs !== preset.hibernateIdleSecs) {
      return false;
    }
    return true;
  }

  let hasDraftChanges = $derived.by(() => {
    if (!pwr || !draft) return false;
    return JSON.stringify(pwr.ac) !== JSON.stringify(draft);
  });

  let visibleDevices = $derived.by(() => {
    if (!pwr) return [];
    return onlyArmedDevices ? pwr.wakeDevices.filter((d) => d.armed) : pwr.wakeDevices;
  });

  let simpleWakeDevices = $derived.by(() => {
    if (!pwr) return [];
    const sorted = [...pwr.wakeDevices].sort((a, b) => {
      if (a.armed !== b.armed) return a.armed ? -1 : 1;
      const order = (cat: string) =>
        cat === '鼠标' ? 0 : cat === '键盘' ? 1 : cat === '网卡' ? 2 : 3;
      return order(a.category) - order(b.category) || a.name.localeCompare(b.name);
    });
    return showAllSimpleWake ? sorted : sorted.filter((d) => d.armed);
  });

  let armedCount = $derived(pwr ? pwr.wakeDevices.filter((d) => d.armed).length : 0);
  let armedMice = $derived(
    pwr ? pwr.wakeDevices.filter((d) => d.armed && d.category === '鼠标') : [],
  );

  async function refresh() {
    if (!appStore.inTauri) return;
    loading = true;
    try {
      const snap = await api.getPowerState();
      pwr = snap;
      draft = { ...snap.ac };
      confirmDisableHiber = false;
      if (snap.diagnostics.requestsElevated || requestsText === null) {
        requestsText = snap.diagnostics.requests;
        requestsElevated = snap.diagnostics.requestsElevated;
      }
    } catch (err) {
      appStore.pushToast('error', `读取电源状态失败：${formatApiError(err)}`);
    } finally {
      loading = false;
    }
  }

  async function switchPlan(guid: string, name: string) {
    appStore.busyLabel = `正在切换电源模式为「${name}」…`;
    try {
      const res = await api.executeAction('power.scheme.set_active', { guid, name });
      await refresh();
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function unlockUltimate() {
    appStore.busyLabel = '正在解锁「卓越性能」电源方案…';
    try {
      const res = await api.executeAction('power.scheme.unlock_ultimate', {});
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function saveAcSettings() {
    if (!draft) return;
    if (draft.cpuMinPct > draft.cpuMaxPct) {
      appStore.pushToast('warn', 'CPU 最小状态不能大于最大状态');
      return;
    }
    appStore.busyLabel = '正在保存电源设置…';
    try {
      const res = await api.executeAction('power.ac_settings.set', { ...draft });
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', `${res.message}（支持审计页一键回滚）`);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function setHibernate(enabled: boolean, mode?: 'full' | 'reduced') {
    confirmDisableHiber = false;
    appStore.busyLabel = enabled ? '正在开启系统休眠…' : '正在关闭休眠并释放 C 盘空间…';
    try {
      const res = await api.executeAction('power.hibernate.set', { enabled, mode: mode ?? null });
      await Promise.all([refresh(), appStore.refreshElevation(), appStore.refreshOverview()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function setFastStartup(enabled: boolean) {
    appStore.busyLabel = `${enabled ? '正在开启' : '正在关闭'}快速启动…`;
    try {
      const res = await api.executeAction('power.fast_startup.set', { enabled });
      await Promise.all([refresh(), appStore.refreshElevation(), appStore.refreshOverview()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function toggleDeviceWake(deviceName: string, nextArmed: boolean) {
    appStore.busyLabel = `${nextArmed ? '正在允许' : '正在禁止'}「${deviceName}」唤醒…`;
    try {
      const res = await api.executeAction('power.device_wake.set', {
        deviceName,
        enabled: nextArmed,
      });
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function disableAllMiceWake() {
    for (const m of armedMice) {
      await toggleDeviceWake(m.name, false);
    }
  }

  async function scanRequestsElevated() {
    appStore.busyLabel = '正在通过 UAC 扫描阻止睡眠的进程与驱动…';
    try {
      const txt = await api.queryPowerRequestsElevated();
      requestsText = txt || '当前没有任何进程或驱动阻止系统睡眠';
      requestsElevated = true;
      await appStore.refreshElevation();
      appStore.pushToast('ok', '已刷新阻止睡眠诊断 (powercfg /requests)');
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function setAwake(mode: KeepAwakeMode) {
    await appStore.setKeepAwake(mode);
    await refresh();
  }

  function minsVal(secs: number): number {
    return Math.round(secs / 60);
  }

  onMount(() => {
    void refresh();
  });
</script>

<div class="mx-auto {isSimple ? 'max-w-5xl space-y-4' : 'max-w-6xl space-y-5'}" data-qs-busy={hasDraftChanges || confirmDisableHiber ? true : undefined}>
  <!-- Mode Header Banner (Always visible, one-click Simple <-> Expert) -->
  <section class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-panel px-5 py-4">
    <div class="space-y-0.5">
      {#if isSimple}
        <h2 class="text-[16px] font-semibold text-ink">
          {#if pwr}
            当前为「<span class="text-accent">{pwr.activePlanName}</span>」模式
            <span class="mx-1 text-ink-subtle font-normal">·</span>
            <span class="text-[14px] font-medium text-ink-muted">
              {pwr.ac.videoIdleSecs === 0 ? '从不息屏' : `${formatTimeoutShort(pwr.ac.videoIdleSecs)}后息屏`}
              /
              {pwr.ac.standbyIdleSecs === 0 ? '从不睡眠' : `${formatTimeoutShort(pwr.ac.standbyIdleSecs)}后睡眠`}
            </span>
          {:else}
            正在读取电脑电源设置…
          {/if}
        </h2>
        <p class="text-[12.5px] text-ink-subtle">
          这里可以调整电脑的省电策略、多久自动黑屏或睡眠，以及防止半夜误触亮屏；所有修改都支持在「审计与回滚」一键还原。
          {#if pwr && pwr.keepAwakeMode !== 'off'}
            <span class="ml-1 inline-flex items-center gap-1 rounded-full bg-warn/15 px-2 py-0.5 text-[11px] font-medium text-warn">
              {pwr.keepAwakeMode === 'system_and_display' ? '临时屏幕常亮中' : '临时防睡眠中'}
            </span>
          {/if}
        </p>
      {:else}
        <h2 class="text-[15.5px] font-semibold text-ink">电源与休眠唤醒 · 专业模式（PowerProf 全量参数）</h2>
        <p class="text-[12px] text-ink-subtle">
          显示电源方案 GUID、CPU / USB / PCIe 底层参数、<code class="font-mono">hiberfil.sys</code> 大小模式、全部唤醒设备与 <code class="font-mono">powercfg</code> 原始诊断输出。
        </p>
      {/if}
    </div>

    <div class="flex flex-wrap items-center gap-2">
      <!-- Page-level prominent Simple / Expert switch -->
      <div
        class="flex items-center rounded-lg border border-border-strong bg-surface p-0.5 text-[12px]"
        role="group"
        aria-label="切换简单或专业模式"
      >
        <button
          type="button"
          onclick={() => void appStore.setUiMode('simple')}
          class="rounded-md px-3 py-1 font-medium transition-all cursor-pointer {isSimple
            ? 'bg-accent text-accent-ink shadow-2xs'
            : 'text-ink-muted hover:text-ink'}"
        >
          简单模式
        </button>
        <button
          type="button"
          onclick={() => void appStore.setUiMode('expert')}
          class="rounded-md px-3 py-1 font-medium transition-all cursor-pointer {!isSimple
            ? 'bg-accent text-accent-ink shadow-2xs'
            : 'text-ink-muted hover:text-ink'}"
        >
          专业模式
        </button>
      </div>

      <button
        type="button"
        onclick={() => { api.invalidateCache('power:'); void refresh(); }}
        disabled={loading || !appStore.inTauri}
        title="重新读取电源状态"
        class="flex items-center gap-1.5 rounded-lg border border-border bg-panel-alt px-2.5 py-1.5 text-[12px] font-medium text-ink-muted hover:border-border-strong hover:text-ink disabled:opacity-50 cursor-pointer"
      >
        <RefreshCw size={13.5} class={loading ? 'animate-spin' : ''} />
        <span>刷新</span>
      </button>
    </div>
  </section>

  <!-- ==================== SIMPLE MODE ==================== -->
  {#if isSimple}
    <!-- 1. Performance & Power Saving Mode -->
    <section class="rounded-xl border border-border bg-panel p-5 space-y-3.5">
      <div class="space-y-0.5">
        <div class="flex items-center gap-2">
          <Zap size={16} class="text-accent" />
          <h3 class="text-[14.5px] font-semibold text-ink">性能与省电模式</h3>
        </div>
        <p class="text-[12px] text-ink-subtle">
          相当于 Windows 里当前生效的“性能与省电规则组合”，点击即可切换；日常办公和打游戏一般保持<strong>「平衡」</strong>就好。
        </p>
      </div>

      {#if pwr}
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
          {#each pwr.plans as plan (plan.guid)}
            {@const meta = describePlan(plan)}
            <button
              type="button"
              onclick={() => !plan.active && void switchPlan(plan.guid, plan.name)}
              disabled={!!appStore.busyLabel}
              class="flex flex-col justify-between rounded-xl border p-4 text-left transition-all cursor-pointer disabled:opacity-60 {plan.active
                ? 'border-accent bg-accent-soft ring-1 ring-accent/30'
                : 'border-border bg-panel-alt hover:border-border-strong hover:bg-panel'}"
            >
              <div class="space-y-2">
                <div class="flex items-center justify-between gap-2">
                  <div class="flex min-w-0 items-center gap-2">
                    <span
                      class="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border {plan.active
                        ? 'border-accent/30 bg-accent/15 text-accent'
                        : 'border-border bg-panel text-ink-muted'}"
                    >
                      {#if meta.kind === 'balanced'}
                        <Gauge size={16} />
                      {:else if meta.kind === 'saver'}
                        <Leaf size={16} />
                      {:else if meta.kind === 'high'}
                        <Flame size={16} />
                      {:else if meta.kind === 'ultimate'}
                        <Sparkles size={16} />
                      {:else}
                        <Sliders size={15} />
                      {/if}
                    </span>
                    <span class="truncate text-[14px] font-semibold text-ink">{plan.name}</span>
                  </div>
                  {#if plan.active}
                    <span class="shrink-0 rounded-full bg-accent px-2.5 py-0.5 text-[10.5px] font-semibold text-accent-ink">
                      当前使用
                    </span>
                  {:else}
                    <span class="shrink-0 rounded-full px-2 py-0.5 text-[10.5px] font-medium {meta.badgeClass}">
                      {meta.badge}
                    </span>
                  {/if}
                </div>
                <p class="text-[12px] leading-relaxed text-ink-muted">{meta.desc}</p>
              </div>
              {#if plan.active && meta.kind === 'balanced'}
                <div class="mt-2.5 text-[11px] font-medium text-ok">✓ 最推荐 · 适合日常与游戏</div>
              {/if}
            </button>
          {/each}
        </div>
      {:else}
        <div class="py-8 text-center text-[12.5px] text-ink-subtle">正在读取本机电源模式…</div>
      {/if}
    </section>

    {#if pwr && draft}
      <!-- 2. Screen Off, Sleep & Common Habits -->
      <section class="rounded-xl border border-border bg-panel p-5 space-y-4">
        <div class="flex flex-wrap items-start justify-between gap-3">
          <div class="space-y-0.5">
            <div class="flex items-center gap-2">
              <Moon size={16} class="text-accent" />
              <h3 class="text-[14.5px] font-semibold text-ink">息屏、睡眠与常用习惯</h3>
            </div>
            <p class="text-[12px] text-ink-subtle">
              修改会保存到当前「<strong>{pwr.activePlanName}</strong>」模式中，调好后记得点右侧「保存设置」。
            </p>
          </div>
          <div class="flex items-center gap-2">
            {#if hasDraftChanges}
              <button
                type="button"
                onclick={() => (draft = pwr ? { ...pwr.ac } : null)}
                class="rounded-lg border border-border bg-panel-alt px-3 py-1.5 text-[12px] text-ink-muted hover:text-ink cursor-pointer"
              >
                撤销修改
              </button>
            {/if}
            <button
              type="button"
              onclick={() => void saveAcSettings()}
              disabled={!hasDraftChanges || !!appStore.busyLabel}
              class="flex items-center gap-1.5 rounded-lg bg-accent px-3.5 py-1.5 text-[12.5px] font-medium text-accent-ink hover:opacity-90 disabled:opacity-40 cursor-pointer"
            >
              <Save size={14} />
              <span>{hasDraftChanges ? '保存设置 *' : '已保存'}</span>
            </button>
          </div>
        </div>

        <!-- One-click friendly presets -->
        <div class="flex flex-wrap items-center gap-2 text-[12px]">
          <span class="text-ink-subtle">快捷预设：</span>
          {#each simpleScenePresets as preset (preset.id)}
            {@const matched = isPresetActive(preset)}
            <button
              type="button"
              title={preset.hint}
              onclick={() => applySimplePreset(preset)}
              class="rounded-full px-3 py-1 font-medium transition-colors cursor-pointer {matched
                ? 'bg-ink text-panel'
                : 'border border-border bg-surface text-ink-muted hover:border-border-strong hover:text-ink'}"
            >
              {preset.label}
            </button>
          {/each}
        </div>

        <!-- Friendly Timeout Cards -->
        <div class="grid grid-cols-1 gap-3 border-t border-border pt-4 sm:grid-cols-3">
          <div class="rounded-xl border border-border bg-panel-alt p-3.5 space-y-2.5">
            <div class="flex items-start justify-between gap-2">
              <div class="flex items-center gap-1.5 text-[13px] font-semibold text-ink">
                <Monitor size={14.5} class="text-accent" />
                <span>多久自动关屏幕</span>
              </div>
              <span class="shrink-0 rounded bg-surface px-1.5 py-0.5 text-[11px] font-medium text-accent">
                {formatTimeoutShort(draft.videoIdleSecs)}
              </span>
            </div>
            <p class="text-[11.5px] text-ink-subtle">离开后黑屏省电，动一下鼠标或键盘就亮</p>
            <select
              aria-label="多久自动关屏幕"
              value={timeoutPresets.some((p) => p.secs === draft!.videoIdleSecs) ? draft.videoIdleSecs : -1}
              onchange={(e) => {
                const n = Number(e.currentTarget.value);
                if (n >= 0 && draft) draft = { ...draft, videoIdleSecs: n };
              }}
              class="w-full rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[12.5px] text-ink outline-none focus:border-accent"
            >
              {#each timeoutPresets as p}
                <option value={p.secs}>{p.label}</option>
              {/each}
              {#if !timeoutPresets.some((p) => p.secs === draft!.videoIdleSecs)}
                <option value={-1}>自定义（{formatTimeoutShort(draft.videoIdleSecs)}）</option>
              {/if}
            </select>
          </div>

          <div class="rounded-xl border border-border bg-panel-alt p-3.5 space-y-2.5">
            <div class="flex items-start justify-between gap-2">
              <div class="flex items-center gap-1.5 text-[13px] font-semibold text-ink">
                <Moon size={14.5} class="text-accent" />
                <span>多久自动睡眠</span>
              </div>
              <span class="shrink-0 rounded bg-surface px-1.5 py-0.5 text-[11px] font-medium text-accent">
                {formatTimeoutShort(draft.standbyIdleSecs)}
              </span>
            </div>
            <p class="text-[11.5px] text-ink-subtle">低功耗待机，打开的软件都在，按键盘秒恢复</p>
            <select
              aria-label="多久自动睡眠"
              value={timeoutPresets.some((p) => p.secs === draft!.standbyIdleSecs) ? draft.standbyIdleSecs : -1}
              onchange={(e) => {
                const n = Number(e.currentTarget.value);
                if (n >= 0 && draft) draft = { ...draft, standbyIdleSecs: n };
              }}
              class="w-full rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[12.5px] text-ink outline-none focus:border-accent"
            >
              {#each timeoutPresets as p}
                <option value={p.secs}>{p.label}</option>
              {/each}
              {#if !timeoutPresets.some((p) => p.secs === draft!.standbyIdleSecs)}
                <option value={-1}>自定义（{formatTimeoutShort(draft.standbyIdleSecs)}）</option>
              {/if}
            </select>
          </div>

          <div class="rounded-xl border border-border bg-panel-alt p-3.5 space-y-2.5 {pwr.caps.hiberFilePresent ? '' : 'opacity-65'}">
            <div class="flex items-start justify-between gap-2">
              <div class="flex items-center gap-1.5 text-[13px] font-semibold text-ink">
                <HardDrive size={14.5} class="text-accent" />
                <span>多久深度休眠</span>
              </div>
              <span class="shrink-0 rounded bg-surface px-1.5 py-0.5 text-[11px] font-medium {pwr.caps.hiberFilePresent ? 'text-accent' : 'text-ink-subtle'}">
                {pwr.caps.hiberFilePresent ? formatTimeoutShort(draft.hibernateIdleSecs) : '未开启'}
              </span>
            </div>
            <p class="text-[11.5px] text-ink-subtle">
              {#if pwr.caps.hiberFilePresent}
                把桌面存到硬盘后断电，更省电、唤醒慢几秒
              {:else}
                下方已关闭深度休眠功能，不会自动进入休眠
              {/if}
            </p>
            <select
              aria-label="多久深度休眠"
              disabled={!pwr.caps.hiberFilePresent}
              value={timeoutPresets.some((p) => p.secs === draft!.hibernateIdleSecs) ? draft.hibernateIdleSecs : -1}
              onchange={(e) => {
                const n = Number(e.currentTarget.value);
                if (n >= 0 && draft) draft = { ...draft, hibernateIdleSecs: n };
              }}
              class="w-full rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[12.5px] text-ink outline-none focus:border-accent disabled:cursor-not-allowed"
            >
              {#each timeoutPresets as p}
                <option value={p.secs}>{p.label}</option>
              {/each}
              {#if !timeoutPresets.some((p) => p.secs === draft!.hibernateIdleSecs)}
                <option value={-1}>自定义（{formatTimeoutShort(draft.hibernateIdleSecs)}）</option>
              {/if}
            </select>
          </div>
        </div>

        <!-- Two Simple Everyday Habits -->
        <div class="grid grid-cols-1 gap-3 border-t border-border pt-4 sm:grid-cols-2">
          <div class="flex items-center justify-between gap-4 rounded-xl border border-border bg-surface/70 px-4 py-3">
            <div class="space-y-0.5">
              <div class="flex items-center gap-1.5 text-[13px] font-medium text-ink">
                <Power size={14} class="text-ink-muted" />
                <span>按一下机箱电源键时</span>
              </div>
              <div class="text-[11.5px] text-ink-subtle">担心猫或小孩误按，可改成“什么都不做”</div>
            </div>
            <select
              aria-label="按一下机箱电源键时"
              bind:value={draft.powerButtonAction}
              class="shrink-0 rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[12px] text-ink outline-none focus:border-accent"
            >
              {#each simpleButtonActions as a}
                <option value={a.val}>{a.label}</option>
              {/each}
            </select>
          </div>

          <div class="flex items-center justify-between gap-4 rounded-xl border border-border bg-surface/70 px-4 py-3">
            <div class="space-y-0.5">
              <div class="text-[13px] font-medium text-ink">睡醒后需要输入密码</div>
              <div class="text-[11.5px] text-ink-subtle">
                {draft.consoleLockOnWake === 1
                  ? '已开启 · 唤醒后先进入锁屏界面（更安全）'
                  : '已关闭 · 唤醒后直接回到桌面'}
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={draft.consoleLockOnWake === 1}
              aria-label="睡醒后需要输入密码"
              onclick={() => {
                if (draft) {
                  draft = { ...draft, consoleLockOnWake: draft.consoleLockOnWake === 1 ? 0 : 1 };
                }
              }}
              class="relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors cursor-pointer {draft.consoleLockOnWake === 1
                ? 'bg-accent'
                : 'bg-border-strong'}"
            >
              <span
                class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform {draft.consoleLockOnWake === 1
                  ? 'translate-x-5.5'
                  : 'translate-x-0.5'}"
              ></span>
            </button>
          </div>
        </div>

        {#if hasDraftChanges}
          <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-accent/35 bg-accent-soft px-3.5 py-2 text-[12px] text-ink">
            <span>你有尚未保存的改动，点击「保存设置」后才会立即生效。</span>
            <button
              type="button"
              onclick={() => void saveAcSettings()}
              disabled={!!appStore.busyLabel}
              class="rounded-md bg-accent px-3 py-1 text-[11.5px] font-medium text-accent-ink hover:opacity-90 cursor-pointer"
            >
              立即保存
            </button>
          </div>
        {/if}
      </section>

      <!-- 3. Temporary Keep Awake & Hibernate/Fast Boot -->
      <div class="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <!-- Left: Temporary Keep Awake -->
        <section class="rounded-xl border border-border bg-panel p-5 space-y-3.5">
          <div class="space-y-0.5">
            <div class="flex items-center gap-2">
              <Coffee size={16} class="text-accent" />
              <h3 class="text-[14.5px] font-semibold text-ink">临时不让电脑睡</h3>
            </div>
            <p class="text-[12px] text-ink-subtle">
              下载大文件、挂机或看视频时临时用；不会改掉上面的设置，退出本软件后自动失效。
            </p>
          </div>

          <div class="space-y-2">
            {#each [
              { id: 'off', label: '正常（关闭）', desc: '按上面设好的时间自动息屏和睡眠' },
              { id: 'system_only', label: '不睡眠，允许息屏', desc: '屏幕照常变黑省电，但下载和后台程序不停' },
              { id: 'system_and_display', label: '屏幕一直亮着', desc: '电脑不睡眠，显示器也不自动黑屏' },
            ] as opt}
              {@const act = pwr.keepAwakeMode === opt.id}
              <button
                type="button"
                onclick={() => void setAwake(opt.id as KeepAwakeMode)}
                disabled={!!appStore.busyLabel}
                class="flex w-full items-center justify-between gap-3 rounded-xl border px-3.5 py-2.5 text-left transition-all cursor-pointer disabled:opacity-50 {act
                  ? 'border-accent bg-accent-soft ring-1 ring-accent/25'
                  : 'border-border bg-panel-alt hover:border-border-strong'}"
              >
                <div class="min-w-0">
                  <div class="text-[13px] font-medium text-ink">{opt.label}</div>
                  <div class="text-[11.5px] text-ink-subtle">{opt.desc}</div>
                </div>
                <span
                  class="h-4 w-4 shrink-0 rounded-full border-2 transition-colors {act
                    ? 'border-accent bg-accent'
                    : 'border-border-strong bg-panel'}"
                ></span>
              </button>
            {/each}
          </div>
        </section>

        <!-- Right: Deep Hibernate & Fast Startup -->
        <section class="rounded-xl border border-border bg-panel p-5 space-y-4">
          <div class="flex items-center justify-between gap-2">
            <div class="flex items-center gap-2">
              <HardDrive size={16} class="text-accent" />
              <h3 class="text-[14.5px] font-semibold text-ink">深度休眠与快速开机</h3>
            </div>
            <span class="rounded-full bg-surface px-2 py-0.5 text-[10.5px] text-ink-subtle ring-1 ring-border">
              修改时需点一次确认弹窗
            </span>
          </div>

          <div class="space-y-2.5 border-t border-border pt-3.5">
            <div class="flex items-start justify-between gap-4">
              <div class="space-y-0.5">
                <div class="text-[13.5px] font-medium text-ink">深度休眠功能</div>
                <div class="text-[12px] text-ink-subtle leading-relaxed">
                  {#if pwr.caps.hiberFilePresent}
                    已开启 · 当前占用了约
                    <strong class="font-mono text-ink">{pwr.hiberFileBytes ? formatBytes(pwr.hiberFileBytes) : '未知'}</strong>
                    C 盘空间。平时只用关机或普通睡眠的话，关掉可以腾出空间。
                  {:else}
                    已关闭 · 已省下 C 盘休眠文件空间（不影响普通睡眠）。
                  {/if}
                </div>
              </div>
              <button
                type="button"
                onclick={() => {
                  if (pwr!.caps.hiberFilePresent) {
                    confirmDisableHiber = !confirmDisableHiber;
                  } else {
                    void setHibernate(true);
                  }
                }}
                disabled={!!appStore.busyLabel}
                class="shrink-0 rounded-lg border px-3 py-1.5 text-[12px] font-medium cursor-pointer disabled:opacity-50 {pwr.caps.hiberFilePresent
                  ? 'border-border bg-panel-alt text-ink hover:border-danger/50 hover:text-danger'
                  : 'border-accent bg-accent text-accent-ink'}"
              >
                {pwr.caps.hiberFilePresent ? '关闭省空间' : '开启休眠'}
              </button>
            </div>

            {#if confirmDisableHiber && pwr.caps.hiberFilePresent}
              <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-warn/45 bg-warn/10 px-3 py-2.5 text-[12px]">
                <div class="flex items-start gap-2 text-ink">
                  <ShieldAlert size={15} class="mt-0.5 shrink-0 text-warn" />
                  <span>
                    关闭后会释放约 <strong>{pwr.hiberFileBytes ? formatBytes(pwr.hiberFileBytes) : ''}</strong> C 盘空间，同时“深度休眠”和“快速开机”会暂时不可用（普通睡眠不受影响）。确定吗？
                  </span>
                </div>
                <div class="flex items-center gap-2 ml-auto">
                  <button
                    type="button"
                    onclick={() => (confirmDisableHiber = false)}
                    class="rounded-md border border-border bg-panel px-2.5 py-1 text-[11.5px] text-ink cursor-pointer"
                  >
                    先保留
                  </button>
                  <button
                    type="button"
                    onclick={() => void setHibernate(false)}
                    disabled={!!appStore.busyLabel}
                    class="rounded-md bg-danger px-2.5 py-1 text-[11.5px] font-medium text-white hover:opacity-90 cursor-pointer"
                  >
                    确定关闭
                  </button>
                </div>
              </div>
            {/if}
          </div>

          <div class="flex items-start justify-between gap-4 border-t border-border pt-3.5">
            <div class="space-y-0.5">
              <div class="text-[13.5px] font-medium text-ink">快速开机</div>
              <div class="text-[12px] text-ink-subtle leading-relaxed">
                让关机后的下次开机更快；如果你打算用手机或局域网<strong>远程开机（WOL）</strong>，建议关掉这项。
                {#if fastStartupBlocked}
                  <span class="block text-warn mt-0.5">需先开启上方“深度休眠功能”才能启用快速开机。</span>
                {/if}
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={!!pwr.caps.fastStartupEnabled}
              aria-label="切换快速开机"
              title={fastStartupBlocked ? '需先开启系统休眠，才能启用快速开机' : ''}
              onclick={() => void setFastStartup(!pwr!.caps.fastStartupEnabled)}
              disabled={!!appStore.busyLabel || fastStartupBlocked}
              class="relative mt-0.5 inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors cursor-pointer disabled:cursor-not-allowed disabled:opacity-50 {pwr.caps.fastStartupEnabled
                ? 'bg-accent'
                : 'bg-border-strong'}"
            >
              <span
                class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform {pwr.caps.fastStartupEnabled
                  ? 'translate-x-5.5'
                  : 'translate-x-0.5'}"
              ></span>
            </button>
          </div>
        </section>
      </div>

      <!-- 4. Anti-Accidental Wake (Collapsed list by default) -->
      <section class="overflow-hidden rounded-xl border border-border bg-panel">
        <div class="flex flex-wrap items-center justify-between gap-3 px-5 py-4">
          <div class="space-y-0.5">
            <div class="flex items-center gap-2">
              <MousePointerClick size={16} class="text-accent" />
              <h3 class="text-[14.5px] font-semibold text-ink">防止半夜自动亮屏</h3>
              {#if armedMice.length === 0}
                <span class="inline-flex items-center gap-1 rounded-full bg-ok/15 px-2 py-0.5 text-[10.5px] font-medium text-ok">
                  <CheckCircle2 size={11} /> 鼠标已防误触
                </span>
              {/if}
            </div>
            <p class="text-[12px] text-ink-subtle">
              电脑睡眠后自己亮屏，最常见原因是桌面震动碰到鼠标；当前有 <strong class="text-ink">{armedCount}</strong> 个设备可以唤醒电脑。
            </p>
          </div>

          <div class="flex flex-wrap items-center gap-2">
            {#if armedMice.length > 0}
              <button
                type="button"
                onclick={() => void disableAllMiceWake()}
                disabled={!!appStore.busyLabel}
                class="rounded-lg border border-warn/45 bg-warn/10 px-3 py-1.5 text-[12px] font-medium text-warn hover:opacity-85 disabled:opacity-50 cursor-pointer"
              >
                一键禁止鼠标唤醒（{armedMice.length} 台 · 推荐）
              </button>
            {/if}
            <button
              type="button"
              onclick={() => (showSimpleWakeList = !showSimpleWakeList)}
              class="inline-flex items-center gap-1 rounded-lg border border-border bg-panel-alt px-3 py-1.5 text-[12px] font-medium text-ink-muted hover:text-ink cursor-pointer"
            >
              <span>{showSimpleWakeList ? '收起设备列表' : '查看具体设备'}</span>
              {#if showSimpleWakeList}
                <ChevronDown size={13.5} />
              {:else}
                <ChevronRight size={13.5} />
              {/if}
            </button>
          </div>
        </div>

        {#if showSimpleWakeList}
          <div class="border-t border-border">
            <div class="flex items-center justify-between gap-2 bg-surface/60 px-5 py-2 text-[11.5px] text-ink-subtle">
              <span>
                {showAllSimpleWake
                  ? `显示全部 ${pwr.wakeDevices.length} 个支持唤醒的设备`
                  : `仅显示当前允许唤醒的 ${armedCount} 个设备`}
              </span>
              <button
                type="button"
                onclick={() => (showAllSimpleWake = !showAllSimpleWake)}
                class="font-medium text-accent hover:underline cursor-pointer"
              >
                {showAllSimpleWake ? '只看已允许的' : `显示全部 (${pwr.wakeDevices.length})`}
              </button>
            </div>

            {#if simpleWakeDevices.length === 0}
              <div class="px-5 py-6 text-center text-[12.5px] text-ink-subtle">
                当前没有允许唤醒电脑的外设（只能通过按机箱电源键唤醒）。
              </div>
            {:else}
              <div class="divide-y divide-border">
                {#each simpleWakeDevices as dev (dev.name)}
                  <div class="flex items-center justify-between gap-4 px-5 py-3 hover:bg-panel-alt/60">
                    <div class="min-w-0 space-y-0.5">
                      <div class="flex items-center gap-2">
                        <span class="shrink-0 rounded bg-surface px-1.5 py-0.5 text-[10.5px] font-medium text-ink-muted ring-1 ring-border">
                          {dev.category}
                        </span>
                        <span class="truncate text-[13px] font-medium text-ink" title={dev.name}>
                          {dev.name}
                        </span>
                      </div>
                      <div class="text-[11.5px] text-ink-subtle">{wakeDeviceTip(dev)}</div>
                    </div>
                    <div class="flex shrink-0 items-center gap-2.5">
                      <span class="hidden text-[11.5px] sm:inline {dev.armed ? 'text-accent' : 'text-ink-subtle'}">
                        {dev.armed ? '允许唤醒' : '已禁止'}
                      </span>
                      <button
                        type="button"
                        role="switch"
                        aria-checked={dev.armed}
                        aria-label={`允许 ${dev.name} 唤醒`}
                        disabled={!!appStore.busyLabel}
                        onclick={() => void toggleDeviceWake(dev.name, !dev.armed)}
                        class="relative inline-flex h-5.5 w-10 shrink-0 items-center rounded-full transition-colors cursor-pointer disabled:opacity-50 {dev.armed
                          ? 'bg-accent'
                          : 'bg-border-strong'}"
                      >
                        <span
                          class="inline-block h-4 w-4 transform rounded-full bg-white shadow-xs transition-transform {dev.armed
                            ? 'translate-x-5'
                            : 'translate-x-0.5'}"
                        ></span>
                      </button>
                    </div>
                  </div>
                {/each}
              </div>
            {/if}
          </div>
        {/if}
      </section>

      <!-- Gentle Expert Mode Link -->
      <div class="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-dashed border-border bg-surface/50 px-4 py-3 text-[12px] text-ink-subtle">
        <span>
          已自动隐藏方案 GUID、CPU 频率限制、USB/PCIe 省电、休眠文件模式与底层唤醒排查日志。
        </span>
        <button
          type="button"
          onclick={() => void appStore.setUiMode('expert')}
          class="shrink-0 font-medium text-accent hover:underline cursor-pointer"
        >
          需要时点此切换到专业模式 →
        </button>
      </div>
    {/if}

  <!-- ==================== EXPERT MODE ==================== -->
  {:else}
    <!-- 1. Power Plans -->
    <section class="rounded-xl border border-border bg-panel p-5 space-y-3.5">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <Zap size={16} class="text-accent" />
          <h3 class="text-[14.5px] font-semibold text-ink">活动电源方案</h3>
        </div>
        {#if pwr && !pwr.hasUltimatePlan}
          <button
            type="button"
            onclick={() => void unlockUltimate()}
            disabled={!!appStore.busyLabel}
            class="flex items-center gap-1.5 rounded-lg border border-border bg-panel-alt px-3 py-1.5 text-[12px] font-medium text-ink hover:border-accent/50 hover:bg-accent-soft disabled:opacity-50 cursor-pointer"
          >
            <Sparkles size={13.5} class="text-accent" />
            <span>解锁「卓越性能」方案</span>
            <span class="rounded bg-warn/15 px-1 text-[10px] text-warn">UAC</span>
          </button>
        {/if}
      </div>

      {#if pwr}
        <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2 lg:grid-cols-4">
          {#each pwr.plans as plan (plan.guid)}
            <button
              type="button"
              onclick={() => !plan.active && void switchPlan(plan.guid, plan.name)}
              disabled={!!appStore.busyLabel}
              class="rounded-lg border p-3.5 text-left transition-all cursor-pointer {plan.active
                ? 'border-accent bg-accent-soft ring-1 ring-accent/30'
                : 'border-border bg-panel-alt hover:border-border-strong'}"
            >
              <div class="flex items-center justify-between gap-2">
                <span class="truncate text-[13.5px] font-semibold text-ink">{plan.name}</span>
                {#if plan.active}
                  <span class="shrink-0 rounded-full bg-accent px-2 py-0.5 text-[10px] font-semibold text-accent-ink">启用中</span>
                {/if}
              </div>
              <div class="mt-1.5 truncate font-mono text-[10.5px] text-ink-subtle">{plan.guid}</div>
            </button>
          {/each}
        </div>
      {:else}
        <div class="py-6 text-center text-[12.5px] text-ink-subtle">正在通过 Win32 PowerProf 读取电源方案…</div>
      {/if}
    </section>

    <!-- 2. Timeouts & Advanced AC Settings -->
    {#if pwr && draft}
      <section class="rounded-xl border border-border bg-panel p-5 space-y-4">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h3 class="text-[14.5px] font-semibold text-ink">
              超时与高级参数（当前方案：{pwr.activePlanName} · 交流电）
            </h3>
            <p class="text-[12px] text-ink-subtle">
              修改多项后点击右侧「保存变更」，将合并为一条可一键回滚的审计快照
            </p>
          </div>
          <div class="flex items-center gap-2">
            {#if hasDraftChanges}
              <button
                type="button"
                onclick={() => (draft = pwr ? { ...pwr.ac } : null)}
                class="rounded-lg border border-border bg-panel-alt px-3 py-1.5 text-[12px] text-ink-muted hover:text-ink cursor-pointer"
              >
                还原编辑
              </button>
            {/if}
            <button
              type="button"
              onclick={() => void saveAcSettings()}
              disabled={!hasDraftChanges || !!appStore.busyLabel}
              class="flex items-center gap-1.5 rounded-lg bg-accent px-3.5 py-1.5 text-[12.5px] font-medium text-accent-ink hover:opacity-90 disabled:opacity-40 cursor-pointer"
            >
              <Save size={14} />
              <span>保存变更</span>
            </button>
          </div>
        </div>

        <!-- Timeouts grid -->
        <div class="grid grid-cols-1 gap-3.5 border-t border-border pt-4 sm:grid-cols-2 lg:grid-cols-4 text-[12.5px]">
          {#each [
            { key: 'videoIdleSecs', label: '关闭显示器（息屏）' },
            { key: 'standbyIdleSecs', label: '进入睡眠 (S3 待机)' },
            { key: 'hibernateIdleSecs', label: '进入休眠 (S4)' },
            { key: 'diskIdleSecs', label: '关闭硬盘超时' },
          ] as f}
            {@const val = draft[f.key as keyof PowerAcSettings] as number}
            <div class="rounded-lg border border-border bg-panel-alt p-3 space-y-2">
              <div class="flex items-center justify-between">
                <span class="font-medium text-ink">{f.label}</span>
                <span class="font-mono text-[11px] text-accent">
                  {val === 0 ? '从不' : `${minsVal(val)} 分钟`}
                </span>
              </div>
              <select
                value={timeoutPresets.some((p) => p.secs === val) ? val : -1}
                onchange={(e) => {
                  const n = Number(e.currentTarget.value);
                  if (n >= 0 && draft) {
                    draft = { ...draft, [f.key]: n };
                  }
                }}
                class="w-full rounded-md border border-border bg-panel px-2 py-1 text-[12px] text-ink outline-none"
              >
                {#each timeoutPresets as p}
                  <option value={p.secs}>{p.label}</option>
                {/each}
                {#if !timeoutPresets.some((p) => p.secs === val)}
                  <option value={-1}>自定义 ({minsVal(val)} 分钟)</option>
                {/if}
              </select>
              <div class="flex items-center gap-1.5 text-[11px] text-ink-subtle">
                <span>自定义(分):</span>
                <input
                  type="number"
                  min="0"
                  max="10080"
                  value={minsVal(val)}
                  oninput={(e) => {
                    const m = Math.max(0, Math.min(10080, Number(e.currentTarget.value) || 0));
                    if (draft) draft = { ...draft, [f.key]: m * 60 };
                  }}
                  class="w-20 rounded border border-border bg-panel px-2 py-0.5 font-mono text-ink outline-none focus:border-accent"
                />
              </div>
            </div>
          {/each}
        </div>

        <!-- Advanced AC settings -->
        <div class="grid grid-cols-1 gap-3 border-t border-border pt-4 sm:grid-cols-2 lg:grid-cols-3 text-[12.5px]">
          <div class="space-y-1">
            <label class="block text-ink-muted" for="p-rtc">允许唤醒定时器 (RTCWAKE)</label>
            <select
              id="p-rtc"
              bind:value={draft.rtcWake}
              class="w-full rounded-lg border border-border bg-surface px-2.5 py-1.5 text-ink outline-none"
            >
              <option value={0}>禁用（阻止定时唤醒）</option>
              <option value={1}>启用（支持 S3/S4 定时唤醒）</option>
              <option value={2}>仅限重要唤醒定时器</option>
            </select>
          </div>

          <div class="space-y-1">
            <label class="block text-ink-muted" for="p-lock">从睡眠唤醒时需要密码</label>
            <select
              id="p-lock"
              bind:value={draft.consoleLockOnWake}
              class="w-full rounded-lg border border-border bg-surface px-2.5 py-1.5 text-ink outline-none"
            >
              <option value={1}>是（推荐，唤醒后锁屏）</option>
              <option value={0}>否（唤醒直接进入桌面）</option>
            </select>
          </div>

          <div class="space-y-1">
            <label class="block text-ink-muted" for="p-usb">USB 选择性暂停</label>
            <select
              id="p-usb"
              bind:value={draft.usbSelectiveSuspend}
              class="w-full rounded-lg border border-border bg-surface px-2.5 py-1.5 text-ink outline-none"
            >
              <option value={1}>已启用（省电）</option>
              <option value={0}>已禁用（防外设断连）</option>
            </select>
          </div>

          <div class="space-y-1">
            <label class="block text-ink-muted" for="p-pcie">PCIe 链路状态电源管理 (ASPM)</label>
            <select
              id="p-pcie"
              bind:value={draft.pcieAspm}
              class="w-full rounded-lg border border-border bg-surface px-2.5 py-1.5 text-ink outline-none"
            >
              <option value={0}>关闭（最高稳定性/延迟最低）</option>
              <option value={1}>中等电源节省</option>
              <option value={2}>最大电源节省</option>
            </select>
          </div>

          <div class="space-y-1">
            <label class="block text-ink-muted" for="p-pbtn">按下机箱电源按钮时</label>
            <select
              id="p-pbtn"
              bind:value={draft.powerButtonAction}
              class="w-full rounded-lg border border-border bg-surface px-2.5 py-1.5 text-ink outline-none"
            >
              {#each buttonActions as a}
                <option value={a.val}>{a.label}</option>
              {/each}
            </select>
          </div>

          <div class="space-y-1">
            <label class="block text-ink-muted" for="p-sbtn">按下睡眠按钮时</label>
            <select
              id="p-sbtn"
              bind:value={draft.sleepButtonAction}
              class="w-full rounded-lg border border-border bg-surface px-2.5 py-1.5 text-ink outline-none"
            >
              {#each buttonActions as a}
                <option value={a.val}>{a.label}</option>
              {/each}
            </select>
          </div>

          <div class="space-y-1">
            <label class="flex justify-between text-ink-muted" for="p-cmin">
              <span>处理器最小状态</span>
              <span class="font-mono text-ink">{draft.cpuMinPct}%</span>
            </label>
            <input
              id="p-cmin"
              type="range"
              min="0"
              max="100"
              bind:value={draft.cpuMinPct}
              oninput={() => {
                if (draft && draft.cpuMinPct > draft.cpuMaxPct) {
                  draft.cpuMaxPct = draft.cpuMinPct;
                }
              }}
              class="w-full accent-accent"
            />
          </div>

          <div class="space-y-1">
            <label class="flex justify-between text-ink-muted" for="p-cmax">
              <span>处理器最大状态</span>
              <span class="font-mono text-ink">{draft.cpuMaxPct}%</span>
            </label>
            <input
              id="p-cmax"
              type="range"
              min="10"
              max="100"
              bind:value={draft.cpuMaxPct}
              oninput={() => {
                if (draft && draft.cpuMaxPct < draft.cpuMinPct) {
                  draft.cpuMinPct = draft.cpuMaxPct;
                }
              }}
              class="w-full accent-accent"
            />
          </div>
        </div>
      </section>

      <!-- 3. Hibernate, Fast Startup & Caffeine -->
      <div class="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <section class="rounded-xl border border-border bg-panel p-5 space-y-4">
          <div class="flex items-center justify-between">
            <div class="flex items-center gap-2">
              <HardDrive size={16} class="text-accent" />
              <h3 class="text-[14px] font-semibold text-ink">休眠与快速启动</h3>
            </div>
            <span class="inline-flex items-center gap-1 rounded bg-warn/15 px-1.5 py-0.5 text-[10px] font-medium text-warn">
              <Shield size={10} /> UAC
            </span>
          </div>

          <div class="flex items-start justify-between gap-4 border-t border-border pt-3.5">
            <div class="space-y-0.5">
              <div class="text-[13px] font-medium text-ink">系统休眠 (S4) & hiberfil.sys</div>
              <div class="text-[12px] text-ink-subtle">
                {#if pwr.caps.hiberFilePresent}
                  当前已启用 · 占用 <span class="font-mono text-ink">{pwr.hiberFileBytes ? formatBytes(pwr.hiberFileBytes) : '未知'}</span>
                  （模式：<span class="font-mono">{pwr.hiberFileMode}</span>）
                {:else}
                  当前已关闭（关闭可释放 C 盘空间，但无法使用 S4 休眠与快速启动）
                {/if}
              </div>
            </div>
            <button
              type="button"
              onclick={() => void setHibernate(!pwr!.caps.hiberFilePresent)}
              disabled={!!appStore.busyLabel}
              class="shrink-0 rounded-lg border px-3 py-1.5 text-[12px] font-medium cursor-pointer disabled:opacity-50 {pwr.caps.hiberFilePresent
                ? 'border-border bg-panel-alt text-ink hover:border-danger/50 hover:text-danger'
                : 'border-accent bg-accent text-accent-ink'}"
            >
              {pwr.caps.hiberFilePresent ? '关闭休眠' : '启用休眠'}
            </button>
          </div>

          {#if pwr.caps.hiberFilePresent}
            <div class="flex items-center justify-between gap-3 rounded-lg bg-surface px-3 py-2 text-[12px]">
              <span class="text-ink-muted">hiberfil.sys 大小模式</span>
              <div class="flex gap-1.5">
                <button
                  type="button"
                  onclick={() => void setHibernate(true, 'full')}
                  disabled={!!appStore.busyLabel}
                  class="rounded px-2.5 py-1 text-[11.5px] font-medium cursor-pointer {pwr.hiberFileMode === 'full'
                    ? 'bg-accent text-accent-ink'
                    : 'bg-panel text-ink-muted ring-1 ring-border hover:text-ink'}"
                >
                  Full（完整 S4 休眠）
                </button>
                <button
                  type="button"
                  onclick={() => void setHibernate(true, 'reduced')}
                  disabled={!!appStore.busyLabel}
                  class="rounded px-2.5 py-1 text-[11.5px] font-medium cursor-pointer {pwr.hiberFileMode === 'reduced'
                    ? 'bg-accent text-accent-ink'
                    : 'bg-panel text-ink-muted ring-1 ring-border hover:text-ink'}"
                >
                  Reduced（精简/仅快启）
                </button>
              </div>
            </div>
          {/if}

          <div class="flex items-start justify-between gap-4 border-t border-border pt-3.5">
            <div class="space-y-0.5">
              <div class="text-[13px] font-medium text-ink">Windows 快速启动 (Hiberboot)</div>
              <div class="text-[12px] text-ink-subtle">
                关机时保存内核会话以加快开机；若需 <strong>S5 WOL 网络唤醒</strong>，建议关闭此项。
                {#if fastStartupBlocked}
                  <span class="block text-warn mt-0.5">需先启用上方系统休眠 (hiberfil.sys) 后才能开启快速启动。</span>
                {/if}
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={!!pwr.caps.fastStartupEnabled}
              aria-label="切换 Windows 快速启动"
              title={fastStartupBlocked ? '需先启用系统休眠 (hiberfil.sys) 后才能开启快速启动' : ''}
              onclick={() => void setFastStartup(!pwr!.caps.fastStartupEnabled)}
              disabled={!!appStore.busyLabel || fastStartupBlocked}
              class="relative mt-0.5 inline-flex h-5.5 w-10 shrink-0 items-center rounded-full transition-colors cursor-pointer disabled:cursor-not-allowed disabled:opacity-50 {pwr.caps.fastStartupEnabled
                ? 'bg-accent'
                : 'bg-border-strong'}"
            >
              <span
                class="inline-block h-4 w-4 transform rounded-full bg-white shadow-xs transition-transform {pwr.caps.fastStartupEnabled
                  ? 'translate-x-5'
                  : 'translate-x-0.5'}"
              ></span>
            </button>
          </div>
        </section>

        <section class="flex flex-col justify-between rounded-xl border border-border bg-panel p-5 space-y-4">
          <div class="space-y-3">
            <div class="flex items-center gap-2">
              <Coffee size={16} class="text-accent" />
              <h3 class="text-[14px] font-semibold text-ink">临时防休眠（咖啡因模式）</h3>
            </div>
            <p class="text-[12px] text-ink-subtle">
              不改动电源方案注册表，纯内存态调用 <code class="font-mono">SetThreadExecutionState</code>，退出软件后自动失效。
            </p>
            <div class="grid grid-cols-3 gap-2">
              {#each [
                { id: 'off', label: '关闭' },
                { id: 'system_only', label: '仅系统唤醒' },
                { id: 'system_and_display', label: '屏幕常亮' },
              ] as opt}
                {@const act = pwr.keepAwakeMode === opt.id}
                <button
                  type="button"
                  onclick={() => void setAwake(opt.id as KeepAwakeMode)}
                  disabled={!!appStore.busyLabel}
                  class="rounded-lg border px-2.5 py-2 text-[12px] font-medium cursor-pointer {act
                    ? 'border-accent bg-accent-soft text-ink'
                    : 'border-border bg-panel-alt text-ink-muted hover:border-border-strong hover:text-ink'}"
                >
                  {opt.label}
                </button>
              {/each}
            </div>
          </div>

          <div class="space-y-1.5 rounded-lg border border-border bg-surface/70 p-3 text-[11.5px] text-ink-subtle">
            <div class="flex items-center gap-1.5 font-medium text-ink-muted">
              <Info size={13} class="text-accent" />
              <span>本机硬件能力自动适配</span>
            </div>
            {#each pwr.unsupportedNotes as note}
              <div>• {note}</div>
            {/each}
          </div>
        </section>
      </div>

      <!-- 4. Hardware Wake Devices -->
      <section class="overflow-hidden rounded-xl border border-border bg-panel">
        <div class="flex flex-wrap items-center justify-between gap-3 border-b border-border px-5 py-3.5">
          <div>
            <div class="flex items-center gap-2">
              <MousePointerClick size={16} class="text-accent" />
              <h3 class="text-[14px] font-semibold text-ink">
                硬件唤醒防误触（已允许 {armedCount} / 共 {pwr.wakeDevices.length} 台可唤醒设备）
              </h3>
            </div>
            <p class="text-[11.5px] text-ink-subtle">
              台式机半夜自动从睡眠醒来，常见元凶为鼠标微动、网卡魔包/模式匹配或 USB4 控制器
            </p>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            {#if armedMice.length > 0}
              <button
                type="button"
                onclick={() => void disableAllMiceWake()}
                disabled={!!appStore.busyLabel}
                class="rounded-lg border border-warn/40 bg-warn/10 px-2.5 py-1.5 text-[11.5px] font-medium text-warn hover:opacity-85 disabled:opacity-50 cursor-pointer"
              >
                一键禁止鼠标唤醒 ({armedMice.length})
              </button>
            {/if}
            <label class="flex items-center gap-1.5 rounded-lg border border-border bg-surface px-2.5 py-1.5 text-[12px] text-ink-muted cursor-pointer select-none">
              <input
                type="checkbox"
                bind:checked={onlyArmedDevices}
                class="h-3.5 w-3.5 accent-accent cursor-pointer"
              />
              <span>仅看已允许唤醒</span>
            </label>
          </div>
        </div>

        <div class="grid grid-cols-1 divide-y divide-border md:grid-cols-2 md:divide-y-0">
          {#each visibleDevices as dev (dev.name)}
            <div class="flex items-center justify-between gap-3 border-b border-border px-5 py-2.5 md:odd:border-r">
              <div class="min-w-0">
                <div class="flex items-center gap-2">
                  <span class="rounded bg-surface px-1.5 py-0.5 text-[10px] font-medium text-ink-muted ring-1 ring-border">
                    {dev.category}
                  </span>
                  <span class="truncate text-[12.5px] font-medium text-ink" title={dev.name}>
                    {dev.name}
                  </span>
                </div>
              </div>
              <button
                type="button"
                role="switch"
                aria-checked={dev.armed}
                aria-label={`允许 ${dev.name} 唤醒`}
                disabled={!!appStore.busyLabel}
                onclick={() => void toggleDeviceWake(dev.name, !dev.armed)}
                class="relative inline-flex h-5 w-9 shrink-0 items-center rounded-full transition-colors cursor-pointer disabled:opacity-50 {dev.armed
                  ? 'bg-accent'
                  : 'bg-border-strong'}"
              >
                <span
                  class="inline-block h-3.5 w-3.5 transform rounded-full bg-white shadow-xs transition-transform {dev.armed
                    ? 'translate-x-4.5'
                    : 'translate-x-0.5'}"
                ></span>
              </button>
            </div>
          {/each}
        </div>
      </section>

      <!-- 5. Wake & Sleep Diagnostics -->
      <section class="rounded-xl border border-border bg-panel p-5 space-y-3.5">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <Activity size={16} class="text-accent" />
            <h3 class="text-[14px] font-semibold text-ink">唤醒与睡眠诊断（powercfg）</h3>
          </div>
          <button
            type="button"
            onclick={() => void scanRequestsElevated()}
            disabled={!!appStore.busyLabel}
            class="flex items-center gap-1.5 rounded-lg border border-border bg-panel-alt px-3 py-1.5 text-[12px] font-medium text-ink hover:border-accent/50 disabled:opacity-50 cursor-pointer"
          >
            <AlertCircle size={13.5} class="text-accent" />
            <span>扫描阻止睡眠项 (/requests)</span>
            {#if !requestsElevated}
              <span class="rounded bg-warn/15 px-1 text-[10px] text-warn">UAC</span>
            {/if}
          </button>
        </div>

        <div class="grid grid-cols-1 gap-3 lg:grid-cols-3 text-[11.5px]">
          <div class="space-y-1.5">
            <div class="font-medium text-ink-muted">上次唤醒原因 (/lastwake)</div>
            <pre class="max-h-44 overflow-auto whitespace-pre-wrap rounded-lg border border-border bg-surface p-3 font-mono text-[11px] text-ink-muted">{pwr.diagnostics.lastWake}</pre>
          </div>
          <div class="space-y-1.5">
            <div class="font-medium text-ink-muted">活动唤醒定时器 (/waketimers)</div>
            <pre class="max-h-44 overflow-auto whitespace-pre-wrap rounded-lg border border-border bg-surface p-3 font-mono text-[11px] text-ink-muted">{pwr.diagnostics.wakeTimers}</pre>
          </div>
          <div class="space-y-1.5">
            <div class="font-medium text-ink-muted">阻止睡眠的程序/驱动 (/requests)</div>
            <pre class="max-h-44 overflow-auto whitespace-pre-wrap rounded-lg border border-border bg-surface p-3 font-mono text-[11px] text-ink-muted">{requestsText ?? pwr.diagnostics.requests}</pre>
          </div>
        </div>
      </section>
    {/if}
  {/if}

  <div bind:this={ecoEl}>
    <EcoQosPanel />
  </div>
</div>
