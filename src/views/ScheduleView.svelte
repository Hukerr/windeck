<script lang="ts">
  import { onMount } from 'svelte';
  import {
    AlarmClock,
    AlertTriangle,
    CheckCircle2,
    ChevronDown,
    ChevronRight,
    Copy,
    Cpu,
    Lock,
    LogOut,
    MonitorOff,
    Moon,
    Play,
    Plus,
    Power,
    RefreshCw,
    RotateCcw,
    Shield,
    Sun,
    Trash2,
    Wifi,
    X,
    XCircle,
  } from 'lucide-svelte';
  import ModeToggle from '../components/ModeToggle.svelte';
  import TimeSyncPanel from '../components/panels/TimeSyncPanel.svelte';
  import { api, formatApiError } from '../lib/api';
  import { appStore } from '../lib/stores/app.svelte';
  import type {
    InstantPowerAction,
    ScheduleStateSnapshot,
    ScheduledActionKind,
  } from '../lib/types';

  let sched = $state<ScheduleStateSnapshot | null>(null);
  let loading = $state(false);
  let delayMins = $state(0);
  let forceClose = $state(false);
  let confirmAction = $state<{ action: InstantPowerAction; label: string } | null>(null);
  let confirmDeleteName = $state<string | null>(null);
  let showSimpleWolDetail = $state(false);
  let remainingSecs = $state(0);
  let timer: ReturnType<typeof setInterval> | null = null;
  let ntpEl = $state<HTMLDivElement | null>(null);

  $effect(() => {
    void appStore.tabRequestNonce;
    const req = appStore.consumeTabFor('schedule');
    if (req === 'ntp') {
      queueMicrotask(() => ntpEl?.scrollIntoView({ behavior: 'smooth', block: 'start' }));
    }
  });

  let isSimple = $derived(appStore.settings.uiMode === 'simple');

  // Create managed task modal
  let createOpen = $state(false);
  let taskName = $state('NightSleep');
  let actionKind = $state<ScheduledActionKind>('hibernate');
  let triggerKind = $state<'once' | 'daily' | 'weekdays' | 'weekends' | 'weekly'>('daily');
  let timeHhmm = $state('01:00');
  let dateYmd = $state(new Date().toISOString().slice(0, 10));
  let selectedDays = $state<string[]>(['mon', 'tue', 'wed', 'thu', 'fri']);
  let wakeToRun = $state(false);
  let idleMins = $state(0);
  let guardProcsText = $state('');
  let deferMins = $state(30);
  let taskForce = $state(false);

  const weekDays = [
    { id: 'mon', label: '周一' },
    { id: 'tue', label: '周二' },
    { id: 'wed', label: '周三' },
    { id: 'thu', label: '周四' },
    { id: 'fri', label: '周五' },
    { id: 'sat', label: '周六' },
    { id: 'sun', label: '周日' },
  ];

  const delayPresets = [
    { mins: 0, label: '立即' },
    { mins: 5, label: '5 分' },
    { mins: 15, label: '15 分' },
    { mins: 30, label: '30 分' },
    { mins: 60, label: '1 小时' },
    { mins: 120, label: '2 小时' },
  ];

  const simpleTemplates: {
    id: string;
    title: string;
    desc: string;
    name: string;
    action: ScheduledActionKind;
    trigger: 'daily' | 'weekdays';
    time: string;
    wake: boolean;
  }[] = [
    {
      id: 'night_off',
      title: '每晚自动关机',
      desc: '适合习惯熬夜或忘关电脑，每晚 00:30 准时关机',
      name: 'NightShutdown',
      action: 'shutdown',
      trigger: 'daily',
      time: '00:30',
      wake: false,
    },
    {
      id: 'night_sleep',
      title: '每晚自动睡眠',
      desc: '保留打开的网页和软件，每晚 01:00 自动低功耗待机',
      name: 'NightSleep',
      action: 'sleep',
      trigger: 'daily',
      time: '01:00',
      wake: false,
    },
    {
      id: 'morning_wake',
      title: '工作日早上自动醒来',
      desc: '从睡眠/深度休眠中自动唤醒，方便直接上班或远程连接',
      name: 'MorningWake',
      action: 'wake_only',
      trigger: 'weekdays',
      time: '08:30',
      wake: true,
    },
  ];

  function openTemplate(tpl: (typeof simpleTemplates)[number]) {
    taskName = tpl.name;
    actionKind = tpl.action;
    triggerKind = tpl.trigger;
    timeHhmm = tpl.time;
    wakeToRun = tpl.wake;
    idleMins = 0;
    guardProcsText = '';
    taskForce = false;
    createOpen = true;
  }

  function formatHms(secs: number): string {
    const s = Math.max(0, Math.floor(secs));
    const h = Math.floor(s / 3600);
    const m = Math.floor((s % 3600) / 60);
    const r = s % 60;
    return `${h.toString().padStart(2, '0')}:${m.toString().padStart(2, '0')}:${r.toString().padStart(2, '0')}`;
  }

  function syncTimer() {
    if (timer) {
      clearInterval(timer);
      timer = null;
    }
    if (sched?.pendingCountdown) {
      remainingSecs = sched.pendingCountdown.remainingSecs;
      timer = setInterval(() => {
        if (remainingSecs <= 1) {
          void refresh();
        } else {
          remainingSecs -= 1;
        }
      }, 1000);
    } else {
      remainingSecs = 0;
    }
  }

  async function refresh() {
    if (!appStore.inTauri) return;
    loading = true;
    try {
      sched = await api.getScheduleState();
      syncTimer();
    } catch (err) {
      appStore.pushToast('error', `读取定时与唤醒状态失败：${formatApiError(err)}`);
    } finally {
      loading = false;
    }
  }

  async function execPowerNow(action: InstantPowerAction, customDelaySecs?: number) {
    confirmAction = null;
    const secs = customDelaySecs ?? Math.max(0, Math.floor((delayMins || 0) * 60));
    appStore.busyLabel = '正在执行电源指令…';
    try {
      const res = await api.executeAction('schedule.power_now', {
        action,
        delaySecs: secs,
        force: forceClose,
      });
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function deferPending(extraMins: number) {
    if (!sched?.pendingCountdown) return;
    const act = sched.pendingCountdown.action as InstantPowerAction;
    await execPowerNow(act, remainingSecs + extraMins * 60);
  }

  async function createTask() {
    if (!taskName.trim()) {
      appStore.pushToast('warn', '请输入任务名称');
      return;
    }
    const guards = guardProcsText
      .split(/[,;，\s]+/)
      .map((s) => s.trim())
      .filter(Boolean);
    appStore.busyLabel = `正在创建定时规则「${taskName.trim()}」…`;
    try {
      const res = await api.executeAction('schedule.task.create', {
        name: taskName.trim(),
        actionKind,
        triggerKind,
        timeHhmm,
        dateYmd: triggerKind === 'once' ? dateYmd : null,
        daysOfWeek: selectedDays,
        wakeToRun: actionKind === 'wake_only' ? true : wakeToRun,
        idleMins: actionKind === 'wake_only' ? 0 : Math.max(0, Math.floor(idleMins || 0)),
        guardProcs: actionKind === 'wake_only' ? [] : guards,
        deferMins: Math.max(0, Math.floor(deferMins || 0)),
        force: taskForce,
      });
      createOpen = false;
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function toggleTask(name: string, enabled: boolean) {
    appStore.busyLabel = `${enabled ? '正在开启' : '正在暂停'}定时规则「${name}」…`;
    try {
      const res = await api.executeAction('schedule.task.toggle', { name, enabled });
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function runTaskNow(name: string) {
    appStore.busyLabel = `正在触发任务「${name}」…`;
    try {
      const res = await api.executeAction('schedule.task.run_now', { name });
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function deleteTask(name: string) {
    confirmDeleteName = null;
    appStore.busyLabel = `正在备份并删除定时规则「${name}」…`;
    try {
      const res = await api.executeAction('schedule.task.delete', { name });
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', `${res.message}（可在审计页一键还原）`);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function copyMac(mac: string) {
    try {
      await navigator.clipboard.writeText(mac);
      appStore.pushToast('info', `已复制网卡 MAC 地址：${mac}`);
    } catch {
      appStore.pushToast('warn', '复制失败');
    }
  }

  function toggleWeekday(id: string) {
    if (selectedDays.includes(id)) {
      selectedDays = selectedDays.filter((d) => d !== id);
    } else {
      selectedDays = [...selectedDays, id];
    }
  }

  async function disableFastStartupInline() {
    appStore.busyLabel = '正在关闭快速开机以优化远程唤醒…';
    try {
      const res = await api.executeAction('power.fast_startup.set', { enabled: false });
      await Promise.all([refresh(), appStore.refreshElevation(), appStore.refreshOverview()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  let enabledTaskCount = $derived(sched ? sched.tasks.filter((t) => t.enabled).length : 0);

  onMount(() => {
    void refresh();
    return () => {
      if (timer) clearInterval(timer);
    };
  });
</script>

<div class="mx-auto {isSimple ? 'max-w-5xl space-y-4' : 'max-w-6xl space-y-5'}" data-qs-busy={confirmAction || confirmDeleteName || delayMins !== 0 || forceClose ? true : undefined}>
  <!-- Header Banner -->
  <section class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-panel px-5 py-4">
    <div class="space-y-0.5">
      {#if isSimple}
        <h2 class="text-[16px] font-semibold text-ink">
          {#if sched}
            当前有 <span class="font-mono text-accent">{enabledTaskCount}</span> 条自动开关机 / 唤醒计划正在生效
          {:else}
            正在读取定时计划…
          {/if}
        </h2>
        <p class="text-[12.5px] text-ink-subtle">
          可以设置“几分钟后自动关机”，或者添加每天固定时间关机、睡眠与早上自动唤醒；所有危险操作都会先让你二次确认。
        </p>
      {:else}
        <h2 class="text-[15.5px] font-semibold text-ink">定时开关机与唤醒 · 专业模式（\PCControl\ 托管任务与 WOL）</h2>
        <p class="text-[12px] text-ink-subtle">
          完整展示 <code class="font-mono">shutdown /a</code>、UEFI/恢复菜单跳转、任务返回码、守护进程顺延、RTCWAKE 与网卡 WOL 寄存器属性。
        </p>
      {/if}
    </div>
    <div class="flex flex-wrap items-center gap-2">
      <ModeToggle />
      <button
        type="button"
        onclick={() => { api.invalidateCache('schedule:'); void refresh(); }}
        disabled={loading || !appStore.inTauri}
        class="flex items-center gap-1.5 rounded-lg border border-border bg-panel-alt px-2.5 py-1.5 text-[12px] font-medium text-ink-muted hover:text-ink disabled:opacity-50 cursor-pointer"
      >
        <RefreshCw size={13.5} class={loading ? 'animate-spin' : ''} />
        <span>刷新</span>
      </button>
    </div>
  </section>

  <!-- Active Countdown Alert Banner (Always shown!) -->
  {#if sched?.pendingCountdown}
    <section class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-danger/45 bg-danger/10 px-5 py-3.5">
      <div class="flex items-center gap-3">
        <AlertTriangle size={18} class="shrink-0 text-danger" />
        <div>
          <div class="text-[13.5px] font-semibold text-ink">
            倒计时进行中：{sched.pendingCountdown.label}
            <span class="ml-2 font-mono text-danger tabular-nums">{formatHms(remainingSecs)}</span>
          </div>
          <div class="text-[11.5px] text-ink-muted">
            {sched.pendingCountdown.force ? '到点后将强制关闭未保存程序' : '到点后正常关闭并等待程序保存'}
          </div>
        </div>
      </div>
      <div class="flex flex-wrap items-center gap-2">
        <button
          type="button"
          onclick={() => void deferPending(15)}
          class="rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[12px] font-medium text-ink hover:border-border-strong cursor-pointer"
        >
          再推迟 15 分钟
        </button>
        <button
          type="button"
          onclick={() => void deferPending(30)}
          class="rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[12px] font-medium text-ink hover:border-border-strong cursor-pointer"
        >
          再推迟 30 分钟
        </button>
        <button
          type="button"
          onclick={() => void execPowerNow('cancel_shutdown')}
          class="flex items-center gap-1 rounded-lg bg-danger px-3 py-1.5 text-[12px] font-medium text-white hover:opacity-90 cursor-pointer"
        >
          <XCircle size={13.5} />
          <span>立即取消</span>
        </button>
      </div>
    </section>
  {/if}

  <!-- ==================== SIMPLE MODE ==================== -->
  {#if isSimple}
    <!-- 1. Quick & Timer Power -->
    <section class="rounded-xl border border-border bg-panel p-5 space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="space-y-0.5">
          <div class="flex items-center gap-2">
            <Power size={16} class="text-accent" />
            <h3 class="text-[14.5px] font-semibold text-ink">快捷锁屏、息屏与倒计时关机</h3>
          </div>
          <p class="text-[12px] text-ink-subtle">点一下即可锁屏或息屏；睡眠、休眠、关机和重启都需要再次确认，防止手滑。</p>
        </div>
        <button
          type="button"
          onclick={() => void execPowerNow('cancel_shutdown')}
          disabled={!appStore.inTauri || !!appStore.busyLabel}
          class="flex items-center gap-1.5 rounded-lg border border-border bg-panel-alt px-3 py-1.5 text-[12px] font-medium text-ink-muted hover:border-ok/50 hover:text-ok disabled:opacity-50 cursor-pointer"
        >
          <XCircle size={13.5} />
          <span>取消定时关机</span>
        </button>
      </div>

      <div class="grid grid-cols-2 gap-3 sm:grid-cols-4">
        <button
          type="button"
          onclick={() => void execPowerNow('lock')}
          disabled={!appStore.inTauri}
          class="rounded-xl border border-border bg-panel-alt p-3.5 text-left transition-colors hover:border-border-strong cursor-pointer"
        >
          <Lock size={17} class="text-accent" />
          <div class="mt-2 text-[13.5px] font-semibold text-ink">立即锁屏</div>
          <div class="mt-0.5 text-[11.5px] text-ink-subtle">暂时离开，锁住桌面防偷看</div>
        </button>
        <button
          type="button"
          onclick={() => void execPowerNow('display_off')}
          disabled={!appStore.inTauri}
          class="rounded-xl border border-border bg-panel-alt p-3.5 text-left transition-colors hover:border-border-strong cursor-pointer"
        >
          <MonitorOff size={17} class="text-accent" />
          <div class="mt-2 text-[13.5px] font-semibold text-ink">只关显示器</div>
          <div class="mt-0.5 text-[11.5px] text-ink-subtle">黑屏省电，下载和软件照常跑</div>
        </button>
        <button
          type="button"
          onclick={() => (confirmAction = { action: 'sleep', label: '立即进入睡眠待机' })}
          disabled={!appStore.inTauri}
          class="rounded-xl border border-border bg-panel-alt p-3.5 text-left transition-colors hover:border-border-strong cursor-pointer"
        >
          <Moon size={17} class="text-accent" />
          <div class="mt-2 text-[13.5px] font-semibold text-ink">进入睡眠</div>
          <div class="mt-0.5 text-[11.5px] text-ink-subtle">低功耗待机，按键盘秒恢复</div>
        </button>
        <button
          type="button"
          onclick={() => (confirmAction = { action: 'hibernate', label: '立即进入深度休眠' })}
          disabled={!appStore.inTauri}
          class="rounded-xl border border-border bg-panel-alt p-3.5 text-left transition-colors hover:border-border-strong cursor-pointer"
        >
          <Moon size={17} class="text-warn" />
          <div class="mt-2 text-[13.5px] font-semibold text-ink">深度休眠</div>
          <div class="mt-0.5 text-[11.5px] text-ink-subtle">保存桌面后断电，拔电源不丢</div>
        </button>
      </div>

      <!-- Friendly countdown timer -->
      <div class="rounded-xl border border-border bg-surface/70 p-4 space-y-3">
        <div class="flex flex-wrap items-center gap-2 text-[12.5px]">
          <span class="font-medium text-ink">多久后执行：</span>
          {#each delayPresets as p}
            <button
              type="button"
              onclick={() => (delayMins = p.mins)}
              class="rounded-full px-3 py-1 text-[12px] font-medium cursor-pointer {delayMins === p.mins
                ? 'bg-ink text-panel'
                : 'bg-panel text-ink-muted ring-1 ring-border hover:text-ink'}"
            >
              {p.label}
            </button>
          {/each}
          <div class="flex items-center gap-1.5 text-[12px] text-ink-subtle">
            <input
              type="number"
              min="0"
              max="10080"
              bind:value={delayMins}
              class="w-18 rounded-lg border border-border bg-panel px-2 py-1 font-mono text-ink outline-none focus:border-accent"
            />
            <span>分钟</span>
          </div>
        </div>

        <div class="flex flex-wrap items-center gap-2.5">
          <button
            type="button"
            onclick={() =>
              (confirmAction = {
                action: 'shutdown',
                label: delayMins > 0 ? `${delayMins} 分钟后自动关机` : '立即关机',
              })}
            class="flex items-center gap-1.5 rounded-lg border border-danger/40 bg-danger/10 px-4 py-2 text-[13px] font-medium text-danger hover:bg-danger/15 cursor-pointer"
          >
            <Power size={14.5} />
            <span>{delayMins > 0 ? `${delayMins} 分钟后关机` : '立即关机'}</span>
          </button>
          <button
            type="button"
            onclick={() =>
              (confirmAction = {
                action: 'restart',
                label: delayMins > 0 ? `${delayMins} 分钟后自动重启` : '立即重启',
              })}
            class="flex items-center gap-1.5 rounded-lg border border-border bg-panel px-4 py-2 text-[13px] font-medium text-ink hover:border-border-strong cursor-pointer"
          >
            <RotateCcw size={14} />
            <span>{delayMins > 0 ? `${delayMins} 分钟后重启` : '立即重启'}</span>
          </button>
          <button
            type="button"
            onclick={() =>
              (confirmAction = {
                action: 'restart_uefi',
                label: '重启并直接进入主板 BIOS 设置界面',
              })}
            class="flex items-center gap-1.5 rounded-lg border border-accent/35 bg-accent-soft px-3.5 py-2 text-[12.5px] font-medium text-accent hover:opacity-90 cursor-pointer"
          >
            <Cpu size={14} />
            <span>重启直进主板 BIOS</span>
          </button>
        </div>

        {#if confirmAction}
          <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-danger/45 bg-danger/10 px-3.5 py-2.5 text-[12.5px]">
            <span class="font-medium text-ink">
              温馨确认：确定要执行 <strong>「{confirmAction.label}」</strong> 吗？
            </span>
            <div class="flex items-center gap-2">
              <button
                type="button"
                onclick={() => (confirmAction = null)}
                class="rounded-md border border-border bg-panel px-3 py-1 text-[12px] text-ink cursor-pointer"
              >
                先取消
              </button>
              <button
                type="button"
                onclick={() => confirmAction && void execPowerNow(confirmAction.action)}
                class="rounded-md bg-danger px-3 py-1 text-[12px] font-medium text-white hover:opacity-90 cursor-pointer"
              >
                确定执行
              </button>
            </div>
          </div>
        {/if}
      </div>
    </section>

    <!-- 2. Everyday Recurring Schedules + Quick Templates -->
    <section class="overflow-hidden rounded-xl border border-border bg-panel">
      <div class="flex flex-wrap items-center justify-between gap-3 border-b border-border px-5 py-4">
        <div class="space-y-0.5">
          <div class="flex items-center gap-2">
            <AlarmClock size={16} class="text-accent" />
            <h3 class="text-[14.5px] font-semibold text-ink">每天自动开关机 / 唤醒计划</h3>
          </div>
          <p class="text-[12px] text-ink-subtle">设好之后关掉本软件窗口也会按时自动执行，随时可以暂停或删除。</p>
        </div>
        <button
          type="button"
          onclick={() => (createOpen = true)}
          disabled={!appStore.inTauri}
          class="flex items-center gap-1.5 rounded-lg bg-accent px-3.5 py-1.5 text-[12.5px] font-medium text-accent-ink hover:opacity-90 cursor-pointer"
        >
          <Plus size={14} />
          <span>添加定时计划</span>
        </button>
      </div>

      <!-- One-click templates -->
      <div class="grid grid-cols-1 gap-2.5 border-b border-border bg-surface/50 px-5 py-3.5 sm:grid-cols-3">
        {#each simpleTemplates as tpl (tpl.id)}
          <button
            type="button"
            onclick={() => openTemplate(tpl)}
            class="flex items-start gap-2.5 rounded-xl border border-border bg-panel p-3 text-left transition-colors hover:border-accent/50 cursor-pointer"
          >
            <span class="mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-lg bg-accent-soft text-accent">
              {#if tpl.action === 'wake_only'}
                <Sun size={14} />
              {:else if tpl.action === 'sleep'}
                <Moon size={14} />
              {:else}
                <Power size={14} />
              {/if}
            </span>
            <div class="min-w-0">
              <div class="text-[12.5px] font-semibold text-ink">+ {tpl.title}</div>
              <div class="mt-0.5 text-[11px] leading-relaxed text-ink-subtle">{tpl.desc}</div>
            </div>
          </button>
        {/each}
      </div>

      {#if !sched || sched.tasks.length === 0}
        <div class="py-10 text-center text-[13px] text-ink-subtle">
          还没有添加自动计划。点上面任意一个常用模板，3 秒就能建好。
        </div>
      {:else}
        <div class="divide-y divide-border">
          {#each sched.tasks as t (t.fullPath)}
            <div class="flex flex-wrap items-center justify-between gap-3.5 px-5 py-3.5 hover:bg-panel-alt/60">
              <div class="min-w-0 flex-1 space-y-0.5">
                <div class="flex flex-wrap items-center gap-2">
                  <span class="text-[14px] font-semibold {t.enabled ? 'text-ink' : 'text-ink-subtle'}">
                    {t.name}
                  </span>
                  <span class="rounded-full bg-surface px-2 py-0.5 text-[10.5px] text-ink-muted ring-1 ring-border">
                    {t.triggerSummary || (t.enabled ? '已启用' : '已暂停')}
                  </span>
                  {#if t.wakeToRun}
                    <span class="rounded-full bg-ok/15 px-2 py-0.5 text-[10.5px] font-medium text-ok">
                      可自动唤醒
                    </span>
                  {/if}
                </div>
                <div class="text-[12px] text-ink-muted">
                  {t.description || '自动定时电源计划'}
                  {#if t.nextRunTime}
                    <span class="ml-2 text-ink-subtle">· 下次执行：{t.nextRunTime}</span>
                  {/if}
                </div>
              </div>

              <div class="flex shrink-0 items-center gap-2.5">
                <button
                  type="button"
                  role="switch"
                  aria-checked={t.enabled}
                  aria-label={`切换 ${t.name}`}
                  disabled={!!appStore.busyLabel}
                  onclick={() => void toggleTask(t.name, !t.enabled)}
                  class="relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors cursor-pointer {t.enabled
                    ? 'bg-accent'
                    : 'bg-border-strong'}"
                >
                  <span
                    class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform {t.enabled
                      ? 'translate-x-5.5'
                      : 'translate-x-0.5'}"
                  ></span>
                </button>
                {#if confirmDeleteName === t.name}
                  <button
                    type="button"
                    onclick={() => void deleteTask(t.name)}
                    class="rounded-md bg-danger px-2.5 py-1 text-[11.5px] font-medium text-white cursor-pointer"
                  >
                    确认删除
                  </button>
                  <button
                    type="button"
                    onclick={() => (confirmDeleteName = null)}
                    class="rounded-md border border-border bg-panel px-2 py-1 text-[11.5px] text-ink-subtle cursor-pointer"
                  >
                    取消
                  </button>
                {:else}
                  <button
                    type="button"
                    onclick={() => (confirmDeleteName = t.name)}
                    title="删除此计划"
                    class="rounded-md border border-border bg-panel p-1.5 text-ink-subtle hover:border-danger/50 hover:text-danger cursor-pointer"
                  >
                    <Trash2 size={13.5} />
                  </button>
                {/if}
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </section>

    <!-- 3. Friendly Auto Power-On & Remote Wake Guide -->
    {#if sched}
      <section class="overflow-hidden rounded-xl border border-border bg-panel">
        <div class="flex flex-wrap items-center justify-between gap-3 px-5 py-4">
          <div class="space-y-0.5">
            <div class="flex items-center gap-2">
              <Wifi size={16} class="text-accent" />
              <h3 class="text-[14.5px] font-semibold text-ink">关于“自动开机”与远程开机</h3>
            </div>
            <p class="text-[12px] text-ink-subtle">
              <strong>睡眠 / 深度休眠</strong>可以直接用上面的软件定时唤醒；如果<strong>彻底关机断电</strong>，需要进主板 BIOS 开启定时开机或远程唤醒。
            </p>
          </div>
          <button
            type="button"
            onclick={() => (showSimpleWolDetail = !showSimpleWolDetail)}
            class="inline-flex items-center gap-1 rounded-lg border border-border bg-panel-alt px-3 py-1.5 text-[12px] font-medium text-ink-muted hover:text-ink cursor-pointer"
          >
            <span>{showSimpleWolDetail ? '收起体检详情' : '查看本机支持情况'}</span>
            {#if showSimpleWolDetail}
              <ChevronDown size={13.5} />
            {:else}
              <ChevronRight size={13.5} />
            {/if}
          </button>
        </div>

        {#if showSimpleWolDetail}
          <div class="grid grid-cols-1 gap-3 border-t border-border p-5 md:grid-cols-3 text-[12px]">
            <div class="rounded-xl border border-border bg-panel-alt p-3.5 space-y-1">
              <div class="flex items-center justify-between font-semibold text-ink">
                <span>软件定时唤醒</span>
                {#if sched.wol.rtcWakeAc >= 1}
                  <CheckCircle2 size={15} class="text-ok" />
                {:else}
                  <AlertTriangle size={15} class="text-warn" />
                {/if}
              </div>
              <p class="text-ink-subtle leading-relaxed">
                {sched.wol.rtcWakeAc >= 1
                  ? '已就绪：电脑处于睡眠或深度休眠时，到点会自动醒来。'
                  : '尚未开启：请到「电源与休眠唤醒 → 专业模式」开启唤醒定时器。'}
              </p>
            </div>
            <div class="rounded-xl border border-border bg-panel-alt p-3.5 space-y-1">
              <div class="flex items-center justify-between font-semibold text-ink">
                <span>远程开机兼容度</span>
                {#if sched.wol.fastStartupEnabled === false}
                  <CheckCircle2 size={15} class="text-ok" />
                {:else}
                  <AlertTriangle size={15} class="text-warn" />
                {/if}
              </div>
              <p class="text-ink-subtle leading-relaxed">
                {#if sched.wol.fastStartupEnabled}
                  当前开启了“快速开机”，可能影响关机后远程唤醒。
                  <button type="button" onclick={() => void disableFastStartupInline()} class="font-medium text-accent underline cursor-pointer">一键关闭</button>
                {:else}
                  已关闭快速开机，对手机/局域网远程开机最友好。
                {/if}
              </p>
            </div>
            <div class="rounded-xl border border-border bg-panel-alt p-3.5 space-y-1">
              <div class="flex items-center justify-between font-semibold text-ink">
                <span>彻底关机定时开机</span>
                <Shield size={15} class="text-accent" />
              </div>
              <p class="text-ink-subtle leading-relaxed">
                点上方「重启直进主板 BIOS」，在 <strong>高级 → APM</strong> 中开启定时开机（RTC）或网卡唤醒（PCI-E）。
              </p>
            </div>
          </div>
        {/if}
      </section>
    {/if}

    <div class="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-dashed border-border bg-surface/50 px-4 py-3 text-[12px] text-ink-subtle">
      <span>已自动隐藏任务计划路径、十六进制返回码、强制关机参数、守护进程白名单与网卡 WOL 寄存器表。</span>
      <button
        type="button"
        onclick={() => void appStore.setUiMode('expert')}
        class="shrink-0 font-medium text-accent hover:underline cursor-pointer"
      >
        需要时点此切换到专业模式 →
      </button>
    </div>

  <!-- ==================== EXPERT MODE ==================== -->
  {:else}
    <!-- 1. Instant & Countdown Power Actions -->
    <section class="rounded-xl border border-border bg-panel p-5 space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="flex items-center gap-2">
          <Power size={16} class="text-accent" />
          <h3 class="text-[14.5px] font-semibold text-ink">即刻 / 倒计时电源操作</h3>
        </div>
        <button
          type="button"
          onclick={() => void execPowerNow('cancel_shutdown')}
          disabled={!appStore.inTauri || !!appStore.busyLabel}
          class="flex items-center gap-1.5 rounded-lg border border-border bg-panel-alt px-2.5 py-1.5 text-[12px] font-medium text-ink-muted hover:border-ok/50 hover:text-ok disabled:opacity-50 cursor-pointer"
        >
          <XCircle size={13.5} />
          <span>取消待执行关机 (shutdown /a)</span>
        </button>
      </div>

      <div class="grid grid-cols-2 gap-2.5 sm:grid-cols-4">
        <button type="button" onclick={() => void execPowerNow('lock')} disabled={!appStore.inTauri} class="flex items-center gap-2.5 rounded-lg border border-border bg-panel-alt px-3.5 py-2.5 text-left hover:border-border-strong cursor-pointer">
          <Lock size={15} class="text-accent shrink-0" />
          <div>
            <div class="text-[12.5px] font-semibold text-ink">立即锁屏</div>
            <div class="text-[10.5px] text-ink-subtle">Win + L</div>
          </div>
        </button>
        <button type="button" onclick={() => void execPowerNow('display_off')} disabled={!appStore.inTauri} class="flex items-center gap-2.5 rounded-lg border border-border bg-panel-alt px-3.5 py-2.5 text-left hover:border-border-strong cursor-pointer">
          <MonitorOff size={15} class="text-accent shrink-0" />
          <div>
            <div class="text-[12.5px] font-semibold text-ink">仅关闭显示器</div>
            <div class="text-[10.5px] text-ink-subtle">后台保持运行</div>
          </div>
        </button>
        <button type="button" onclick={() => (confirmAction = { action: 'sleep', label: '立即进入 S3 睡眠' })} disabled={!appStore.inTauri} class="flex items-center gap-2.5 rounded-lg border border-border bg-panel-alt px-3.5 py-2.5 text-left hover:border-border-strong cursor-pointer">
          <Moon size={15} class="text-accent shrink-0" />
          <div>
            <div class="text-[12.5px] font-semibold text-ink">睡眠 (S3)</div>
            <div class="text-[10.5px] text-ink-subtle">内存保活秒唤醒</div>
          </div>
        </button>
        <button type="button" onclick={() => (confirmAction = { action: 'hibernate', label: '立即进入 S4 休眠' })} disabled={!appStore.inTauri} class="flex items-center gap-2.5 rounded-lg border border-border bg-panel-alt px-3.5 py-2.5 text-left hover:border-border-strong cursor-pointer">
          <Moon size={15} class="text-warn shrink-0" />
          <div>
            <div class="text-[12.5px] font-semibold text-ink">休眠 (S4)</div>
            <div class="text-[10.5px] text-ink-subtle">断电保存现场</div>
          </div>
        </button>
      </div>

      <div class="rounded-lg border border-border bg-surface/70 p-3.5 space-y-3">
        <div class="flex flex-wrap items-center justify-between gap-2 text-[12px]">
          <div class="flex flex-wrap items-center gap-1.5">
            <span class="font-medium text-ink-muted">倒计时延迟：</span>
            {#each delayPresets as p}
              <button
                type="button"
                onclick={() => (delayMins = p.mins)}
                class="rounded-md px-2 py-1 text-[11.5px] font-medium cursor-pointer {delayMins === p.mins
                  ? 'bg-accent text-accent-ink'
                  : 'bg-panel text-ink-muted ring-1 ring-border hover:text-ink'}"
              >
                {p.label}
              </button>
            {/each}
            <input type="number" min="0" max="10080" bind:value={delayMins} class="ml-1 w-18 rounded-md border border-border bg-panel px-2 py-1 font-mono text-[11.5px] text-ink outline-none focus:border-accent" />
            <span class="text-ink-subtle">分钟</span>
          </div>
          <label class="flex items-center gap-1.5 text-ink-muted cursor-pointer select-none">
            <input type="checkbox" bind:checked={forceClose} class="h-3.5 w-3.5 accent-danger cursor-pointer" />
            <span>强制关闭未保存应用 (/f)</span>
          </label>
        </div>

        <div class="flex flex-wrap gap-2">
          <button type="button" onclick={() => (confirmAction = { action: 'shutdown', label: delayMins > 0 ? `${delayMins} 分钟后关机` : '立即关机' })} class="flex items-center gap-1.5 rounded-lg border border-danger/35 bg-danger/10 px-3.5 py-2 text-[12.5px] font-medium text-danger hover:bg-danger/15 cursor-pointer">
            <Power size={14} /><span>{delayMins > 0 ? `${delayMins} 分钟后关机` : '关机'}</span>
          </button>
          <button type="button" onclick={() => (confirmAction = { action: 'restart', label: delayMins > 0 ? `${delayMins} 分钟后重启` : '立即重启' })} class="flex items-center gap-1.5 rounded-lg border border-border bg-panel px-3.5 py-2 text-[12.5px] font-medium text-ink hover:border-border-strong cursor-pointer">
            <RotateCcw size={14} /><span>{delayMins > 0 ? `${delayMins} 分钟后重启` : '重启'}</span>
          </button>
          <button type="button" onclick={() => (confirmAction = { action: 'restart_uefi', label: '重启并直接进入主板 UEFI BIOS' })} class="flex items-center gap-1.5 rounded-lg border border-accent/40 bg-accent-soft px-3.5 py-2 text-[12.5px] font-medium text-accent hover:opacity-90 cursor-pointer">
            <Cpu size={14} /><span>重启直进 UEFI BIOS</span><span class="rounded bg-warn/15 px-1 text-[10px] text-warn">UAC</span>
          </button>
          <button type="button" onclick={() => (confirmAction = { action: 'restart_recovery', label: '重启进入 Windows 高级启动菜单' })} class="flex items-center gap-1.5 rounded-lg border border-border bg-panel px-3 py-2 text-[12.5px] text-ink-muted hover:text-ink cursor-pointer">
            <span>高级启动菜单</span>
          </button>
          <button type="button" onclick={() => (confirmAction = { action: 'sign_out', label: '注销当前 Windows 会话' })} class="flex items-center gap-1.5 rounded-lg border border-border bg-panel px-3 py-2 text-[12.5px] text-ink-muted hover:text-ink cursor-pointer">
            <LogOut size={13.5} /><span>注销</span>
          </button>
        </div>

        {#if confirmAction}
          <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-danger/45 bg-danger/10 px-3.5 py-2.5 text-[12.5px]">
            <span class="font-medium text-ink">二次确认：确定要执行 <strong>「{confirmAction.label}」</strong> 吗？</span>
            <div class="flex items-center gap-2">
              <button type="button" onclick={() => (confirmAction = null)} class="rounded-md border border-border bg-panel px-3 py-1 text-[12px] text-ink-muted hover:text-ink cursor-pointer">取消</button>
              <button type="button" onclick={() => confirmAction && void execPowerNow(confirmAction.action)} class="rounded-md bg-danger px-3 py-1 text-[12px] font-medium text-white hover:opacity-90 cursor-pointer">确认执行</button>
            </div>
          </div>
        {/if}
      </div>
    </section>

    <!-- 2. Managed Scheduled Tasks (\PCControl\) -->
    <section class="overflow-hidden rounded-xl border border-border bg-panel">
      <div class="flex flex-wrap items-center justify-between gap-3 border-b border-border px-5 py-3.5">
        <div>
          <div class="flex items-center gap-2">
            <AlarmClock size={16} class="text-accent" />
            <h3 class="text-[14px] font-semibold text-ink">托管定时任务（<code class="font-mono text-[12.5px]">\PCControl\</code>）</h3>
          </div>
          <p class="text-[11.5px] text-ink-subtle">无头模式静默运行（零黑框），支持 S3/S4 WakeToRun 与守护进程冲突顺延</p>
        </div>
        <button type="button" onclick={() => (createOpen = true)} disabled={!appStore.inTauri} class="flex items-center gap-1.5 rounded-lg bg-accent px-3 py-1.5 text-[12px] font-medium text-accent-ink hover:opacity-90 cursor-pointer">
          <Plus size={14} /><span>新建定时规则</span>
        </button>
      </div>

      {#if !sched || sched.tasks.length === 0}
        <div class="py-12 text-center text-[13px] text-ink-subtle">当前 <code class="font-mono">\PCControl\</code> 下暂无托管定时任务。</div>
      {:else}
        <div class="divide-y divide-border">
          {#each sched.tasks as t (t.fullPath)}
            <div class="flex flex-wrap items-center gap-3.5 px-5 py-3 hover:bg-panel-alt/60">
              <button
                type="button"
                role="switch"
                aria-checked={t.enabled}
                aria-label={`切换 ${t.name}`}
                disabled={!!appStore.busyLabel}
                onclick={() => void toggleTask(t.name, !t.enabled)}
                class="relative inline-flex h-5 w-9 shrink-0 items-center rounded-full transition-colors cursor-pointer {t.enabled ? 'bg-accent' : 'bg-border-strong'}"
              >
                <span class="inline-block h-3.5 w-3.5 transform rounded-full bg-white shadow-xs transition-transform {t.enabled ? 'translate-x-4.5' : 'translate-x-0.5'}"></span>
              </button>
              <div class="min-w-0 flex-1 space-y-0.5">
                <div class="flex flex-wrap items-center gap-1.5">
                  <span class="text-[13.5px] font-semibold {t.enabled ? 'text-ink' : 'text-ink-subtle line-through'}">{t.name}</span>
                  <span class="rounded bg-surface px-1.5 py-0.5 text-[10.5px] text-ink-muted ring-1 ring-border">{t.triggerSummary || t.state}</span>
                  {#if t.wakeToRun}
                    <span class="rounded bg-ok/15 px-1.5 py-0.5 text-[10px] font-medium text-ok">WakeToRun</span>
                  {/if}
                  {#if t.runOnlyIfIdle}
                    <span class="rounded bg-accent-soft px-1.5 py-0.5 text-[10px] font-medium text-accent">仅空闲</span>
                  {/if}
                </div>
                {#if t.description}
                  <div class="text-[12px] text-ink-muted">{t.description}</div>
                {/if}
                <div class="flex flex-wrap gap-4 font-mono text-[11px] text-ink-subtle">
                  <span>下次：{t.nextRunTime ?? '无计划'}</span>
                  <span>上次：{t.lastRunTime ?? '从未运行'}</span>
                  {#if t.lastTaskResult !== null}
                    <span>返回码：0x{(t.lastTaskResult >>> 0).toString(16)}</span>
                  {/if}
                </div>
              </div>
              <div class="flex shrink-0 items-center gap-1.5">
                <button type="button" onclick={() => void runTaskNow(t.name)} title="立即触发运行" class="rounded-md border border-border bg-panel p-1.5 text-ink-subtle hover:border-accent hover:text-accent cursor-pointer">
                  <Play size={13} />
                </button>
                {#if confirmDeleteName === t.name}
                  <button type="button" onclick={() => void deleteTask(t.name)} class="rounded-md bg-danger px-2 py-1 text-[11px] font-medium text-white cursor-pointer">确认删除</button>
                  <button type="button" onclick={() => (confirmDeleteName = null)} class="rounded-md border border-border bg-panel px-1.5 py-1 text-[11px] text-ink-subtle cursor-pointer">取消</button>
                {:else}
                  <button type="button" onclick={() => (confirmDeleteName = t.name)} title="删除并备份 XML 快照" class="rounded-md border border-border bg-panel p-1.5 text-ink-subtle hover:border-danger/50 hover:text-danger cursor-pointer">
                    <Trash2 size={13} />
                  </button>
                {/if}
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </section>

    <!-- 3. S5 Cold Boot & WOL Table -->
    {#if sched}
      <section class="rounded-xl border border-border bg-panel p-5 space-y-4">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <Wifi size={16} class="text-accent" />
            <h3 class="text-[14px] font-semibold text-ink">自动开机硬件边界 & 本机 WOL 网络唤醒体检</h3>
          </div>
          <span class="font-mono text-[11.5px] text-ink-subtle">{sched.wol.boardLabel}</span>
        </div>

        <div class="grid grid-cols-1 gap-2.5 md:grid-cols-3 text-[12px]">
          <div class="rounded-lg border border-border bg-panel-alt p-3">
            <div class="flex items-center justify-between font-medium text-ink">
              <span>S3/S4 定时唤醒 (RTCWAKE)</span>
              {#if sched.wol.rtcWakeAc >= 1}<CheckCircle2 size={15} class="text-ok" />{:else}<AlertTriangle size={15} class="text-warn" />{/if}
            </div>
            <p class="mt-1 text-[11.5px] text-ink-subtle">
              {sched.wol.rtcWakeAc === 1 ? '已启用：支持唤醒 S3/S4 中的电脑。' : sched.wol.rtcWakeAc === 2 ? '仅重要定时器：建议在电源页改为启用。' : '当前已禁用：需在电源页开启 RTCWAKE。'}
            </p>
          </div>
          <div class="rounded-lg border border-border bg-panel-alt p-3">
            <div class="flex items-center justify-between font-medium text-ink">
              <span>Windows 快速启动与 WOL</span>
              {#if sched.wol.fastStartupEnabled === false}<CheckCircle2 size={15} class="text-ok" />{:else}<AlertTriangle size={15} class="text-warn" />{/if}
            </div>
            <p class="mt-1 text-[11.5px] text-ink-subtle">
              {#if sched.wol.fastStartupEnabled}
                当前已开启，可能阻止 S5 魔包。
                <button type="button" onclick={() => void disableFastStartupInline()} class="ml-1 font-medium text-accent underline cursor-pointer">一键关闭</button>
              {:else}
                已关闭，对 S5 WOL 最友好。
              {/if}
            </p>
          </div>
          <div class="rounded-lg border border-border bg-panel-alt p-3">
            <div class="flex items-center justify-between font-medium text-ink">
              <span>S5 断电自动开机</span>
              <Shield size={15} class="text-accent" />
            </div>
            <p class="mt-1 text-[11.5px] text-ink-subtle">
              请进 BIOS <code class="font-mono">Advanced → APM</code> 开启 <strong>Power On By RTC</strong> / <strong>Power On By PCI-E</strong>（关闭 ErP）。
            </p>
          </div>
        </div>

        {#if sched.wol.nics.length > 0}
          <div class="overflow-x-auto rounded-lg border border-border">
            <table class="w-full text-left text-[12px]">
              <thead class="border-b border-border bg-panel-alt text-[11px] text-ink-subtle">
                <tr>
                  <th class="px-3.5 py-2 font-medium">物理网卡</th>
                  <th class="px-3.5 py-2 font-medium">MAC / IPv4</th>
                  <th class="px-3.5 py-2 font-medium">设备唤醒</th>
                  <th class="px-3.5 py-2 font-medium">魔包唤醒</th>
                  <th class="px-3.5 py-2 font-medium">S5 魔包</th>
                  <th class="px-3.5 py-2 font-medium">节能 EEE</th>
                </tr>
              </thead>
              <tbody class="divide-y divide-border">
                {#each sched.wol.nics as nic}
                  <tr>
                    <td class="px-3.5 py-2.5">
                      <div class="font-medium text-ink">
                        {nic.name}
                        <span class="ml-1 rounded px-1.5 py-0.5 text-[10px] {nic.status === 'Up' ? 'bg-ok/15 text-ok' : 'bg-surface text-ink-subtle'}">
                          {nic.status} · {nic.linkSpeed}
                        </span>
                      </div>
                      <div class="text-[11px] text-ink-subtle">{nic.description}</div>
                    </td>
                    <td class="px-3.5 py-2.5 font-mono text-[11px]">
                      <button type="button" onclick={() => void copyMac(nic.macAddress)} class="inline-flex items-center gap-1 text-ink hover:text-accent cursor-pointer">
                        <span>{nic.macAddress}</span><Copy size={11} class="text-ink-subtle" />
                      </button>
                      {#if nic.ipv4.length > 0}<div class="text-ink-subtle">{nic.ipv4.join(', ')}</div>{/if}
                    </td>
                    <td class="px-3.5 py-2.5"><span class="rounded px-1.5 py-0.5 text-[10.5px] {nic.wakeArmed ? 'bg-ok/15 text-ok' : 'bg-surface text-ink-subtle'}">{nic.wakeArmed ? '已允许' : '未允许'}</span></td>
                    <td class="px-3.5 py-2.5 text-ink-muted">{nic.magicPacket ?? '—'}</td>
                    <td class="px-3.5 py-2.5 text-ink-muted">{nic.magicPacketS5 ?? '—'}</td>
                    <td class="px-3.5 py-2.5 text-ink-muted">{nic.eee ?? '—'}</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {/if}
      </section>
    {/if}
  {/if}

  <div bind:this={ntpEl}>
    <TimeSyncPanel />
  </div>
</div>

<!-- Create Managed Schedule Task Modal (adapts cleanly to Simple vs Expert) -->
{#if createOpen}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="fixed inset-0 z-50 flex items-center justify-center bg-black/45 p-4 backdrop-blur-[2px]"
    onclick={(e) => { if (e.target === e.currentTarget) createOpen = false; }}
    onkeydown={(e) => { if (e.key === 'Escape') createOpen = false; }}
  >
    <div class="w-full max-w-xl rounded-xl border border-border-strong bg-panel shadow-2xl" role="dialog" aria-modal="true">
      <div class="flex items-center justify-between border-b border-border px-5 py-3.5">
        <h3 class="text-[14.5px] font-semibold text-ink">
          {isSimple ? '添加自动开关机 / 唤醒计划' : '新建托管定时规则（\\PCControl\\）'}
        </h3>
        <button type="button" onclick={() => (createOpen = false)} class="rounded p-1 text-ink-subtle hover:bg-surface hover:text-ink cursor-pointer">
          <X size={15} />
        </button>
      </div>

      <div class="max-h-[72vh] overflow-y-auto space-y-3.5 p-5 text-[12.5px]">
        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div>
            <label class="mb-1 block font-medium text-ink" for="sc-name">计划名称（字母/数字）*</label>
            <input id="sc-name" bind:value={taskName} type="text" placeholder="如：NightShutdown" class="w-full rounded-lg border border-border bg-surface px-3 py-1.5 text-ink outline-none focus:border-accent" />
          </div>
          <div>
            <label class="mb-1 block font-medium text-ink" for="sc-act">到点做什么</label>
            <select id="sc-act" bind:value={actionKind} class="w-full rounded-lg border border-border bg-surface px-2.5 py-1.5 text-ink outline-none">
              <option value="shutdown">自动关机</option>
              <option value="restart">自动重启</option>
              <option value="sleep">{isSimple ? '自动睡眠待机' : '定时睡眠 (S3)'}</option>
              <option value="hibernate">{isSimple ? '自动深度休眠' : '定时休眠 (S4)'}</option>
              <option value="display_off">仅关闭屏幕</option>
              <option value="wake_only">{isSimple ? '自动唤醒电脑（从睡眠/休眠）' : '仅定时唤醒（从 S3/S4 醒来）'}</option>
            </select>
          </div>
        </div>

        <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <div>
            <label class="mb-1 block font-medium text-ink" for="sc-trig">重复频率</label>
            <select id="sc-trig" bind:value={triggerKind} class="w-full rounded-lg border border-border bg-surface px-2.5 py-1.5 text-ink outline-none">
              <option value="daily">每天</option>
              <option value="weekdays">工作日（周一至周五）</option>
              <option value="weekends">周末（周六、周日）</option>
              <option value="weekly">自定义星期</option>
              <option value="once">仅执行一次</option>
            </select>
          </div>
          <div>
            <label class="mb-1 block font-medium text-ink" for="sc-time">执行时间</label>
            <input id="sc-time" bind:value={timeHhmm} type="time" class="w-full rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-ink outline-none focus:border-accent" />
          </div>
        </div>

        {#if triggerKind === 'once'}
          <div>
            <label class="mb-1 block font-medium text-ink" for="sc-date">执行日期</label>
            <input id="sc-date" bind:value={dateYmd} type="date" class="w-full rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-ink outline-none focus:border-accent" />
          </div>
        {:else if triggerKind === 'weekly'}
          <div>
            <div class="mb-1.5 font-medium text-ink">选择星期</div>
            <div class="flex flex-wrap gap-1.5">
              {#each weekDays as wd}
                {@const on = selectedDays.includes(wd.id)}
                <button type="button" onclick={() => toggleWeekday(wd.id)} class="rounded-md px-2.5 py-1 text-[12px] font-medium cursor-pointer {on ? 'bg-accent text-accent-ink' : 'bg-surface text-ink-muted ring-1 ring-border'}">{wd.label}</button>
              {/each}
            </div>
          </div>
        {/if}

        <label class="flex items-start gap-2.5 rounded-lg border border-border bg-surface px-3 py-2.5 cursor-pointer">
          <input type="checkbox" checked={actionKind === 'wake_only' ? true : wakeToRun} disabled={actionKind === 'wake_only'} onchange={(e) => (wakeToRun = e.currentTarget.checked)} class="mt-0.5 h-4 w-4 accent-accent cursor-pointer" />
          <div>
            <div class="font-medium text-ink">
              {isSimple ? '如果电脑正在睡眠/休眠，到点自动叫醒执行' : '允许唤醒处于睡眠 (S3) / 休眠 (S4) 的电脑执行 (WakeToRun)'}
            </div>
            <div class="text-[11px] text-ink-subtle">
              {isSimple ? '彻底断电关机无法由软件唤醒' : '依赖电源设置中的 RTCWAKE = 启用'}
            </div>
          </div>
        </label>

        {#if !isSimple && actionKind !== 'wake_only'}
          <div class="grid grid-cols-1 gap-3 border-t border-border pt-3 sm:grid-cols-2">
            <div>
              <label class="mb-1 block font-medium text-ink" for="sc-idle">仅空闲超过（分钟，0=不限）</label>
              <input id="sc-idle" bind:value={idleMins} type="number" min="0" max="240" class="w-full rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-ink outline-none focus:border-accent" />
            </div>
            <div>
              <label class="mb-1 block font-medium text-ink" for="sc-defer">命中守护进程时顺延（分钟）</label>
              <input id="sc-defer" bind:value={deferMins} type="number" min="0" max="240" class="w-full rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-ink outline-none focus:border-accent" />
            </div>
          </div>
          <div>
            <label class="mb-1 block font-medium text-ink" for="sc-guard">守护进程白名单（逗号分隔，可选）</label>
            <input id="sc-guard" bind:value={guardProcsText} type="text" placeholder="如：qbittorrent.exe, blender.exe" class="w-full rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent" />
          </div>
          {#if actionKind === 'shutdown' || actionKind === 'restart'}
            <label class="flex items-center gap-2 text-ink-muted cursor-pointer">
              <input type="checkbox" bind:checked={taskForce} class="h-4 w-4 accent-danger cursor-pointer" />
              <span>强制关闭未保存的应用 (/f)</span>
            </label>
          {/if}
        {/if}
      </div>

      <div class="flex items-center justify-end gap-2 border-t border-border bg-panel-alt px-5 py-3">
        <button type="button" onclick={() => (createOpen = false)} class="rounded-lg border border-border bg-panel px-3.5 py-1.5 text-[12.5px] text-ink-muted hover:text-ink cursor-pointer">取消</button>
        <button type="button" onclick={() => void createTask()} disabled={!!appStore.busyLabel} class="rounded-lg bg-accent px-4 py-1.5 text-[12.5px] font-medium text-accent-ink hover:opacity-90 disabled:opacity-50 cursor-pointer">
          {isSimple ? '保存计划' : '创建任务 (需 UAC)'}
        </button>
      </div>
    </div>
  </div>
{/if}
