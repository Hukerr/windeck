<script lang="ts">
  import { onMount } from 'svelte';
  import {
    AlertTriangle,
    BellOff,
    Check,
    Clock,
    ExternalLink,
    FolderOpen,
    FolderPlus,
    Lock,
    Pause,
    Play,
    RefreshCw,
    RotateCcw,
    Save,
    Shield,
    ShieldAlert,
    ShieldCheck,
    Trash2,
  } from 'lucide-svelte';
  import ModeToggle from '../components/ModeToggle.svelte';
  import CertBlockerPanel from '../components/panels/CertBlockerPanel.svelte';
  import LinkInspectorPanel from '../components/panels/LinkInspectorPanel.svelte';
  import { api, formatApiError } from '../lib/api';
  import { appStore } from '../lib/stores/app.svelte';
  import type {
    DefenderInfo,
    RecommendedDefenderExclusion,
    SecuritySnapshot,
  } from '../lib/types';

  let secData = $state<SecuritySnapshot | null>(null);
  let activeTab = $state<'main' | 'inspector'>(
    appStore.activeRoute === 'security' && appStore.activeTab === 'inspector' ? 'inspector' : 'main',
  );
  let loading = $state(false);
  let startHour = $state(8);
  let endHour = $state(23);
  let noAutoReboot = $state(false);
  let screenLockMins = $state(0);
  let screenLockSaving = $state(false);
  let privacyBusyKey = $state<string | null>(null);
  let newExclPath = $state('');
  let recExcls = $state<RecommendedDefenderExclusion[]>([]);
  let confirmUacLevel = $state<number | null>(null);
  let defenderEl = $state<HTMLElement | null>(null);
  let certEl = $state<HTMLDivElement | null>(null);

  $effect(() => {
    void appStore.tabRequestNonce;
    const req = appStore.consumeTabFor('security');
    if (req === 'inspector') {
      activeTab = 'inspector';
    } else if (req === 'certs') {
      activeTab = 'main';
      if (!secData && !loading) void refresh();
      queueMicrotask(() => certEl?.scrollIntoView({ behavior: 'smooth', block: 'start' }));
    } else if (req === 'defender') {
      activeTab = 'main';
      if (!secData && !loading) void refresh();
      queueMicrotask(() => defenderEl?.scrollIntoView({ behavior: 'smooth', block: 'start' }));
    } else if (req === 'main') {
      activeTab = 'main';
      if (!secData && !loading) void refresh();
    }
  });

  let isSimple = $derived(appStore.settings.uiMode === 'simple');

  let osBuildNumber = $derived.by(() => {
    const raw = appStore.overview?.osBuild ?? '';
    const major = parseInt(raw.split('.')[0] ?? '0', 10);
    return Number.isFinite(major) ? major : 0;
  });

  let isWin11_24H2Plus = $derived(osBuildNumber >= 26100);

  let activeHoursSpan = $derived((Number(endHour) + 24 - Number(startHour)) % 24);
  let activeHoursValid = $derived(activeHoursSpan >= 1 && activeHoursSpan <= 18);

  let anySwitchBusy = $derived(!!privacyBusyKey || !!appStore.busyLabel);

  const uacLevels = [
    {
      level: 3,
      title: '始终通知（最严格）',
      badge: '高安全',
      badgeCls: 'bg-accent-soft text-accent',
      desc: '不管是软件还是你自己改 Windows 设置，都会暗屏弹窗确认。',
    },
    {
      level: 2,
      title: '默认推荐（平衡）',
      badge: '最推荐',
      badgeCls: 'bg-ok/15 text-ok',
      desc: '只在程序尝试修改系统时暗屏弹窗确认，日常最安心也不烦人。',
    },
    {
      level: 1,
      title: '仅弹窗不暗屏',
      badge: '较宽松',
      badgeCls: 'bg-warn/15 text-warn',
      desc: '同样会提示确认，但屏幕不会变暗（如果黑屏闪烁卡顿可选这项）。',
    },
    {
      level: 0,
      title: '从不通知（不推荐）',
      badge: '高风险',
      badgeCls: 'bg-danger/15 text-danger',
      desc: '关闭所有管理员确认弹窗，恶意软件可能静默修改系统。',
    },
  ];

  // Strictly non-admin HKCU preference items (no UAC prompt required).
  const nonAdminPrivacyItems: {
    key: keyof SecuritySnapshot['privacy'];
    title: string;
    desc: string;
    goodState: 'on' | 'off' | 'any';
    badge?: string;
  }[] = [
    {
      key: 'clipboardHistory',
      title: '剪贴板历史记录 (Win + V)',
      desc: '自动记住最近复制过的多条文字和截图，按 Win+V 随时粘贴历史内容。',
      goodState: 'on',
      badge: '强烈推荐',
    },
    {
      key: 'quietNotifications',
      title: '系统横幅通知静音（勿扰）',
      desc: '开启后不再在屏幕右下角弹出打扰性的系统通知横幅。',
      goodState: 'any',
    },
    {
      key: 'startRecommendations',
      title: '开始菜单应用推荐与广告',
      desc: '微软在开始菜单里推送的推广应用和提示，一般建议关闭更清爽。',
      goodState: 'off',
      badge: '建议关闭',
    },
    {
      key: 'lockScreenTips',
      title: '锁屏界面趣闻与小提示',
      desc: '锁屏壁纸上显示的文字提示与资讯链接，关闭后锁屏更干净。',
      goodState: 'off',
      badge: '建议关闭',
    },
    {
      key: 'windowsTips',
      title: 'Windows 使用技巧弹窗',
      desc: '偶尔弹出的系统功能推广建议，不需要时可关闭。',
      goodState: 'off',
    },
    {
      key: 'advertisingId',
      title: '个性化广告追踪 ID',
      desc: '允许应用使用设备广告 ID 展示定向广告，注重隐私建议关闭。',
      goodState: 'off',
      badge: '建议关闭',
    },
    {
      key: 'gameBarEnabled',
      title: 'Xbox Game Bar 后台录制',
      desc: '不用 Win+G 录屏的话，关掉可减少游戏时的轻微后台开销。',
      goodState: 'any',
    },
    {
      key: 'explorerSyncAds',
      title: '资源管理器 OneDrive 推广横幅',
      desc: '去掉文件资源管理器顶部弹出的 OneDrive 备份/会员订阅提示条。',
      goodState: 'off',
      badge: '建议关闭',
    },
    {
      key: 'settingsAds',
      title: 'Windows 设置页推广与推荐内容',
      desc: '隐藏系统「设置」中的微软账号、Office 365 和 Game Pass 推荐卡片。',
      goodState: 'off',
      badge: '建议关闭',
    },
    {
      key: 'tailoredExperiences',
      title: '基于诊断数据的个性化推荐',
      desc: '不允许微软用你的使用习惯数据来推送提示和广告建议。',
      goodState: 'off',
    },
  ];

  // Admin-policy HKCU\Software\Policies\Microsoft\Windows\* toggles (require elevation on Win11).
  const adminUserPolicyItems: {
    key: 'copilotEnabled' | 'recallEnabled';
    title: string;
    desc: string;
    regPath: string;
    badge: string;
  }[] = [
    {
      key: 'copilotEnabled',
      title: 'Windows Copilot AI 入口',
      desc: '通过组策略禁用 Copilot 侧边栏入口（恢复开启时自动删除策略值，不留残留）。',
      regPath: 'HKCU\\Software\\Policies\\Microsoft\\Windows\\WindowsCopilot\\TurnOffWindowsCopilot',
      badge: '建议关闭',
    },
    {
      key: 'recallEnabled',
      title: 'Windows Recall AI 屏幕快照',
      desc: '禁止系统定期截屏记录操作历史用于 AI 回溯，保护隐私与磁盘寿命（恢复时删除策略值）。',
      regPath: 'HKCU\\Software\\Policies\\Microsoft\\Windows\\WindowsAI\\DisableAIDataAnalysis',
      badge: '隐私推荐关闭',
    },
  ];

  const lockPresets = [
    { mins: 0, label: '不自动屏保锁屏' },
    { mins: 5, label: '5 分钟' },
    { mins: 10, label: '10 分钟' },
    { mins: 15, label: '15 分钟' },
    { mins: 30, label: '30 分钟' },
    { mins: 60, label: '1 小时' },
  ];

  let isCustomLockMins = $derived(
    !lockPresets.some((lp) => lp.mins === Number(screenLockMins)),
  );

  async function refresh() {
    if (!appStore.inTauri) return;
    loading = true;
    try {
      const snap = await api.getSecuritySnapshot(true);
      secData = snap;
      startHour = snap.windowsUpdate.activeHoursStart;
      endHour = snap.windowsUpdate.activeHoursEnd;
      noAutoReboot = snap.windowsUpdate.noAutoRebootWithUsers;
      screenLockMins = Math.round((snap.login.screenLockTimeoutSecs || 0) / 60);
      confirmUacLevel = null;
      void refreshRecExcls(snap.defender.exclusionPaths);
    } catch (err) {
      appStore.pushToast('error', `读取安全与更新策略失败：${formatApiError(err)}`);
    } finally {
      loading = false;
    }
  }

  async function pauseUpdates(days: number) {
    if (appStore.busyLabel) return;
    appStore.busyLabel = days === 0 ? '正在恢复 Windows 自动更新…' : `正在暂停更新 ${days} 天…`;
    try {
      const res = await api.executeAction('security.update.pause', { days });
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function saveUpdatePolicy() {
    if (appStore.busyLabel) return;
    if (!activeHoursValid) {
      appStore.pushToast(
        'warn',
        `Windows 11 活跃时间跨度必须在 1–18 小时之间（当前为 ${activeHoursSpan} 小时）`,
      );
      return;
    }
    appStore.busyLabel = '正在保存更新活跃时间与防重启策略…';
    try {
      const res = await api.executeAction('security.update.policy', {
        activeHoursStart: Number(startHour),
        activeHoursEnd: Number(endHour),
        noAutoRebootWithUsers: noAutoReboot,
      });
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function setUacLevel(level: number) {
    if (appStore.busyLabel) return;
    confirmUacLevel = null;
    appStore.busyLabel = '正在调整管理员确认弹窗等级…';
    try {
      const res = await api.executeAction('security.uac.set', { level });
      await Promise.all([refresh(), appStore.refreshElevation()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function refreshRecExcls(existing: string[]) {
    if (!appStore.inTauri) return;
    try {
      recExcls = await api.listRecommendedDefenderExclusions(existing);
    } catch {
      // ignore
    }
  }

  async function pickDefenderFolder() {
    if (!appStore.inTauri) return;
    try {
      const picked = await api.pickPathDialog({
        pickFolder: true,
        title: '选择要加入 Windows Defender 排除项的目录',
      });
      if (picked) newExclPath = picked;
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }

  async function loadDefenderElevated() {
    if (appStore.busyLabel) return;
    appStore.busyLabel = '正在以管理员权限读取杀毒排除目录…';
    try {
      const info = await api.queryDefenderElevated();
      if (secData) secData = { ...secData, defender: info };
      await Promise.all([appStore.refreshElevation(), refreshRecExcls(info.exclusionPaths)]);
      appStore.pushToast('ok', '已刷新 Defender 排除目录列表');
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function modifyDefenderExcl(op: 'add' | 'remove', path: string) {
    if (appStore.busyLabel) return;
    const clean = path.trim().replace(/^"+|"+$/g, '');
    if (!clean) {
      appStore.pushToast('warn', '请输入完整的文件夹绝对路径（如 D:\\Code）');
      return;
    }
    appStore.busyLabel = `${op === 'add' ? '正在添加' : '正在移除'}杀毒排除目录…`;
    try {
      const res = await api.executeAction('security.defender.exclusion', { op, path: clean });
      if (op === 'add') newExclPath = '';
      const after = res.after as { defender?: DefenderInfo | null } | null;
      if (after?.defender && secData) {
        secData = { ...secData, defender: after.defender };
        await Promise.all([
          appStore.refreshElevation(),
          refreshRecExcls(after.defender.exclusionPaths),
        ]);
      } else {
        await Promise.all([refresh(), appStore.refreshElevation()]);
      }
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      appStore.busyLabel = null;
    }
  }

  async function togglePrivacy(key: string, enabled: boolean, isAdminPolicy = false) {
    if (privacyBusyKey || appStore.busyLabel) return;
    privacyBusyKey = key;
    if (isAdminPolicy) {
      appStore.busyLabel =
        key === 'bingSearchEnabled' && enabled
          ? '正在移除残留搜索策略（需管理员）…'
          : '正在应用用户组策略（需管理员）…';
    }
    try {
      const res = await api.executeAction('security.privacy.set', { key, enabled });
      await Promise.all([
        refresh(),
        isAdminPolicy ? appStore.refreshElevation() : Promise.resolve(),
      ]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      privacyBusyKey = null;
      if (isAdminPolicy) appStore.busyLabel = null;
    }
  }

  async function togglePolicyTweak(
    key: 'telemetryMinimal' | 'deviceMetadataBlocked',
    enabled: boolean,
  ) {
    if (privacyBusyKey || appStore.busyLabel) return;
    privacyBusyKey = key;
    appStore.busyLabel = '正在应用系统级隐私策略（需管理员）…';
    try {
      const res = await api.executeAction('security.policy_tweak.set', { key, enabled });
      await Promise.all([refresh(), appStore.refreshElevation(), appStore.refreshAudits()]);
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      privacyBusyKey = null;
      appStore.busyLabel = null;
    }
  }

  async function saveScreenLock() {
    if (screenLockSaving || appStore.busyLabel) return;
    screenLockSaving = true;
    try {
      const timeoutSecs = Math.max(0, Number(screenLockMins) || 0) * 60;
      const res = await api.executeAction('security.screen_lock.set', {
        timeoutSecs,
        secure: timeoutSecs > 0 ? true : (secData?.login.screenSaverSecure ?? true),
      });
      await refresh();
      appStore.pushToast('ok', res.message);
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      screenLockSaving = false;
    }
  }

  onMount(() => {
    if (activeTab === 'main') {
      void refresh();
    }
  });
</script>

{#if activeTab === 'inspector'}
  <LinkInspectorPanel />
{:else}
<div class="mx-auto {isSimple ? 'max-w-5xl space-y-4' : 'max-w-6xl space-y-5'}">
  <!-- Header -->
  <section class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-panel px-5 py-4">
    <div class="space-y-0.5">
      {#if isSimple}
        <h2 class="text-[16px] font-semibold text-ink">
          安全、Windows 更新与隐私勿扰
        </h2>
        <p class="text-[12.5px] text-ink-subtle">
          可以临时暂停烦人的系统更新、防止更新后半夜自动重启、关掉系统广告推荐，所有改动都可一键撤销。
        </p>
      {:else}
        <h2 class="text-[15.5px] font-semibold text-ink">安全与更新策略 · 专业模式（Update / UAC / Defender / 隐私）</h2>
        <p class="text-[12px] text-ink-subtle">
          完整显示 UAC 注册表值、Windows Update 暂停期限与组策略防重启、Microsoft Defender 排除路径（拦截盘符根目录与系统目录）。
        </p>
      {/if}
    </div>
    <div class="flex flex-wrap items-center gap-2">
      <ModeToggle />
      <button type="button" onclick={() => { api.invalidateCache('security:'); void refresh(); }} disabled={loading || !appStore.inTauri} class="flex items-center gap-1.5 rounded-lg border border-border bg-panel-alt px-2.5 py-1.5 text-[12px] font-medium text-ink-muted hover:text-ink cursor-pointer">
        <RefreshCw size={13.5} class={loading ? 'animate-spin' : ''} /><span>刷新</span>
      </button>
    </div>
  </section>

  {#if !secData}
    <div class="rounded-xl border border-border bg-panel py-14 text-center text-[13px] text-ink-subtle">正在读取系统安全与更新策略…</div>
  {:else}
    <!-- 1. Windows Update Pause & Anti-Auto-Reboot -->
    <section class="rounded-xl border border-border bg-panel p-5 space-y-4">
      <div class="flex flex-wrap items-start justify-between gap-3">
        <div class="space-y-0.5">
          <div class="flex items-center gap-2">
            <Clock size={16} class="text-accent" />
            <h3 class="text-[14.5px] font-semibold text-ink">Windows 系统更新控制</h3>
            {#if secData.windowsUpdate.pausedUntil}
              <span class="rounded-full bg-warn/15 px-2.5 py-0.5 text-[10.5px] font-medium text-warn">
                已暂停至 {secData.windowsUpdate.pausedUntil}
              </span>
            {:else}
              <span class="rounded-full bg-ok/15 px-2.5 py-0.5 text-[10.5px] font-medium text-ok">正常自动更新</span>
            {/if}
          </div>
          <p class="text-[12px] text-ink-subtle">
            不建议彻底破坏更新服务；用微软官方「暂停更新」最安全，到期或随时都可以一键恢复。
          </p>
        </div>

        <div class="flex flex-wrap gap-1.5 text-[12px]">
          <button type="button" onclick={() => void pauseUpdates(7)} disabled={!!appStore.busyLabel} class="flex items-center gap-1 rounded-lg border border-border bg-panel-alt px-2.5 py-1.5 font-medium text-ink hover:border-accent/50 disabled:opacity-50 cursor-pointer"><Pause size={12} /><span>暂停 7 天</span></button>
          <button type="button" onclick={() => void pauseUpdates(14)} disabled={!!appStore.busyLabel} class="flex items-center gap-1 rounded-lg border border-border bg-panel-alt px-2.5 py-1.5 font-medium text-ink hover:border-accent/50 disabled:opacity-50 cursor-pointer"><Pause size={12} /><span>暂停 14 天</span></button>
          <button type="button" onclick={() => void pauseUpdates(35)} disabled={!!appStore.busyLabel} class="flex items-center gap-1 rounded-lg border border-border bg-panel-alt px-2.5 py-1.5 font-medium text-ink hover:border-warn/50 disabled:opacity-50 cursor-pointer"><Pause size={12} /><span>暂停 35 天</span></button>
          {#if secData.windowsUpdate.pausedUntil}
            <button type="button" onclick={() => void pauseUpdates(0)} disabled={!!appStore.busyLabel} class="flex items-center gap-1 rounded-lg bg-accent px-3 py-1.5 font-medium text-accent-ink disabled:opacity-50 cursor-pointer"><Play size={12} /><span>立即恢复</span></button>
          {/if}
        </div>
      </div>

      <div class="flex flex-wrap items-center justify-between gap-4 border-t border-border pt-4 text-[12.5px]">
        <div class="flex flex-wrap items-center gap-2.5">
          <span class="text-ink-muted">平时用电脑的时间段（不打扰重启）：</span>
          <select bind:value={startHour} class="rounded-lg border border-border bg-surface px-2 py-1 font-mono text-ink outline-none">
            {#each Array.from({ length: 24 }, (_, i) => i) as h}
              <option value={h}>{String(h).padStart(2, '0')}:00</option>
            {/each}
          </select>
          <span class="text-ink-subtle">到</span>
          <select bind:value={endHour} class="rounded-lg border border-border bg-surface px-2 py-1 font-mono text-ink outline-none">
            {#each Array.from({ length: 24 }, (_, i) => i) as h}
              <option value={h}>{String(h).padStart(2, '0')}:00</option>
            {/each}
          </select>
          <span class="text-[11px] {activeHoursValid ? 'text-ink-subtle' : 'font-medium text-danger'}">
            {activeHoursValid
              ? `跨度 ${activeHoursSpan} 小时`
              : `跨度 ${activeHoursSpan} 小时（Win11 限制 1–18 小时）`}
          </span>
        </div>

        <label class="flex items-center gap-2 text-ink cursor-pointer">
          <input type="checkbox" bind:checked={noAutoReboot} class="h-4 w-4 accent-accent cursor-pointer" />
          <span>禁止更新后在已登录时擅自自动重启</span>
        </label>

        <button
          type="button"
          onclick={() => void saveUpdatePolicy()}
          disabled={!!appStore.busyLabel || !activeHoursValid}
          class="flex items-center gap-1.5 rounded-lg bg-accent px-3.5 py-1.5 text-[12px] font-medium text-accent-ink disabled:opacity-45 cursor-pointer"
        >
          <Save size={13.5} /><span>保存更新策略</span>
        </button>
      </div>
    </section>

    <!-- 2A. Non-Admin Privacy & Do Not Disturb -->
    <section class="overflow-hidden rounded-xl border border-border bg-panel">
      <div class="border-b border-border px-5 py-3.5">
        <div class="flex flex-wrap items-center gap-2">
          <BellOff size={16} class="text-accent" />
          <h3 class="text-[14.5px] font-semibold text-ink">隐私清理、去推荐与通知勿扰</h3>
          <span class="rounded-full bg-ok/15 px-2 py-0.5 text-[10px] font-medium text-ok">免管理员弹窗</span>
        </div>
        <p class="text-[12px] text-ink-subtle">当前用户偏好设置，关掉 Windows 自带小广告与推荐提示，免 UAC 弹窗、即时生效。</p>
      </div>
      <div class="divide-y divide-border">
        {#each nonAdminPrivacyItems as item (item.key)}
          {@const on = secData.privacy[item.key]}
          <div class="flex items-center justify-between gap-4 px-5 py-3.5 hover:bg-panel-alt/60">
            <div class="space-y-0.5">
              <div class="flex flex-wrap items-center gap-1.5">
                <span class="text-[13.5px] font-semibold text-ink">{item.title}</span>
                {#if item.badge}
                  <span class="rounded-full px-2 py-0.5 text-[10px] font-medium {item.goodState === 'on' ? 'bg-ok/15 text-ok' : 'bg-warn/15 text-warn'}">
                    {item.badge}
                  </span>
                {/if}
              </div>
              <p class="text-[12px] text-ink-muted">{item.desc}</p>
            </div>
            <div class="flex shrink-0 items-center gap-2.5">
              <span class="hidden text-[11.5px] sm:inline {on ? 'text-accent' : 'text-ink-subtle'}">{on ? '已开启' : '已关闭'}</span>
              <button
                type="button"
                role="switch"
                aria-checked={on}
                aria-label={item.title}
                disabled={anySwitchBusy}
                onclick={() => void togglePrivacy(item.key, !on, false)}
                class="relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors disabled:opacity-50 cursor-pointer {on ? 'bg-accent' : 'bg-border-strong'}"
              >
                <span class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform {on ? 'translate-x-5.5' : 'translate-x-0.5'}"></span>
              </button>
            </div>
          </div>
        {/each}
      </div>
    </section>

    <!-- 2B. Admin-Only Policy Toggles (HKCU\Software\Policies & HKLM\SOFTWARE\Policies) -->
    <section class="overflow-hidden rounded-xl border border-border bg-panel">
      <div class="border-b border-border px-5 py-3.5">
        <div class="flex flex-wrap items-center gap-2">
          <Shield size={16} class="text-warn" />
          <h3 class="text-[14.5px] font-semibold text-ink">Windows 组策略开关（搜索 / AI / 遥测）</h3>
          <span class="rounded bg-warn/15 px-1.5 py-0.5 text-[10px] font-medium text-warn">需管理员权限 (UAC)</span>
        </div>
        <p class="text-[12px] text-ink-subtle">
          Windows 11 已锁定 Policies 注册表分支权限，下列策略需通过管理员提权写入；恢复默认时会彻底删除策略值，不留「由组织管理」残留。
        </p>
      </div>
      <div class="divide-y divide-border">
        <!-- Taskbar / Start Bing Search Policy (26H2-safe handling) -->
        <div class="flex flex-wrap items-center justify-between gap-4 bg-surface/35 px-5 py-3.5 hover:bg-panel-alt/60">
          <div class="min-w-0 flex-1 space-y-1">
            <div class="flex flex-wrap items-center gap-1.5">
              <span class="text-[13.5px] font-semibold text-ink">开始菜单 / 任务栏网页搜索策略</span>
              <span class="rounded bg-warn/15 px-1.5 py-0.5 text-[10px] text-warn">需管理员</span>
              {#if !secData.privacy.bingSearchEnabled}
                <span class="inline-flex items-center gap-1 rounded-full bg-danger/15 px-2 py-0.5 text-[10px] font-medium text-danger">
                  <AlertTriangle size={10.5} /> 检测到禁用策略残留
                </span>
              {:else if isWin11_24H2Plus}
                <span class="rounded-full bg-accent-soft px-2 py-0.5 text-[10px] font-medium text-accent">
                  Win11 24H2/26H2 安全保护
                </span>
              {/if}
            </div>
            {#if !secData.privacy.bingSearchEnabled}
              <p class="text-[12px] text-danger">
                当前检测到组策略 <code class="font-mono">DisableSearchBoxSuggestions = 1</code>。在 Win11 24H2/26H2 上该策略易与 SearchHost 冲突导致任务栏搜索框失灵，建议立即移除残留策略并恢复搜索。
              </p>
            {:else if isWin11_24H2Plus}
              <p class="text-[12px] text-ink-muted">
                Win11 24H2/26H2（Build {osBuildNumber}）写入 <code class="font-mono">DisableSearchBoxSuggestions=1</code> 易导致任务栏 SearchHost 异常，已禁用写入。请改用系统原生「搜索权限」设置关闭云内容搜索与搜索亮点。
              </p>
            {:else}
              <p class="text-[12px] text-ink-muted">
                通过组策略控制搜索框网页建议；也可直接前往 Windows 原生「搜索权限」设置管理。
              </p>
            {/if}
            {#if !isSimple}
              <div class="font-mono text-[10.5px] text-ink-subtle">
                HKCU\Software\Policies\Microsoft\Windows\Explorer\DisableSearchBoxSuggestions（不触碰受 UCPD 保护的 BingSearchEnabled）
              </div>
            {/if}
          </div>
          <div class="flex shrink-0 flex-wrap items-center gap-2">
            {#if !secData.privacy.bingSearchEnabled}
              <button
                type="button"
                disabled={anySwitchBusy}
                onclick={() => void togglePrivacy('bingSearchEnabled', true, true)}
                class="inline-flex items-center gap-1.5 rounded-lg bg-accent px-3 py-1.5 text-[12px] font-medium text-accent-ink disabled:opacity-50 cursor-pointer"
              >
                <RotateCcw size={13} />
                <span>移除残留策略并恢复搜索</span>
              </button>
              <button
                type="button"
                onclick={() => appStore.navigate('system', 'repair')}
                class="rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[11.5px] text-ink-muted hover:text-ink cursor-pointer"
              >
                搜索急救 →
              </button>
            {:else if isWin11_24H2Plus}
              <a
                href="ms-settings:search-permissions"
                class="inline-flex items-center gap-1.5 rounded-lg border border-accent/50 bg-accent-soft px-3 py-1.5 text-[12px] font-medium text-accent hover:bg-accent hover:text-white"
              >
                <ExternalLink size={13} />
                <span>去系统设置关闭</span>
              </a>
            {:else}
              <a
                href="ms-settings:search-permissions"
                class="inline-flex items-center gap-1 rounded-md border border-border bg-panel px-2.5 py-1 text-[11.5px] text-ink-subtle hover:text-accent"
              >
                <ExternalLink size={12} />
                <span>去系统设置关闭</span>
              </a>
              <span class="hidden text-[11.5px] sm:inline text-accent">已开启</span>
              <button
                type="button"
                role="switch"
                aria-checked={secData.privacy.bingSearchEnabled}
                aria-label="开始菜单 Bing 网页搜索策略"
                disabled={anySwitchBusy}
                onclick={() => void togglePrivacy('bingSearchEnabled', false, true)}
                class="relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors disabled:opacity-50 cursor-pointer bg-accent"
              >
                <span class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform translate-x-5.5"></span>
              </button>
            {/if}
          </div>
        </div>

        <!-- Admin User Policy Toggles: Copilot & Recall -->
        {#each adminUserPolicyItems as item (item.key)}
          {@const on = secData.privacy[item.key]}
          <div class="flex items-center justify-between gap-4 bg-surface/35 px-5 py-3.5 hover:bg-panel-alt/60">
            <div class="space-y-0.5">
              <div class="flex flex-wrap items-center gap-1.5">
                <span class="text-[13.5px] font-semibold text-ink">{item.title}</span>
                <span class="rounded-full bg-warn/15 px-2 py-0.5 text-[10px] font-medium text-warn">{item.badge}</span>
                <span class="rounded bg-warn/15 px-1.5 py-0.5 text-[10px] text-warn">需管理员</span>
              </div>
              <p class="text-[12px] text-ink-muted">{item.desc}</p>
              {#if !isSimple}
                <div class="font-mono text-[10.5px] text-ink-subtle">{item.regPath}</div>
              {/if}
            </div>
            <div class="flex shrink-0 items-center gap-2.5">
              <span class="hidden text-[11.5px] sm:inline {on ? 'text-accent' : 'text-ink-subtle'}">{on ? '系统默认' : '策略已禁'}</span>
              <button
                type="button"
                role="switch"
                aria-checked={on}
                aria-label={item.title}
                disabled={anySwitchBusy}
                onclick={() => void togglePrivacy(item.key, !on, true)}
                class="relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors disabled:opacity-50 cursor-pointer {on ? 'bg-accent' : 'bg-border-strong'}"
              >
                <span class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform {on ? 'translate-x-5.5' : 'translate-x-0.5'}"></span>
              </button>
            </div>
          </div>
        {/each}

        <!-- Elevated machine-wide telemetry & device metadata policies -->
        <div class="flex items-center justify-between gap-4 bg-surface/35 px-5 py-3.5 hover:bg-panel-alt/60">
          <div class="space-y-0.5">
            <div class="flex flex-wrap items-center gap-1.5">
              <span class="text-[13.5px] font-semibold text-ink">将 Windows 诊断遥测上报降至最低</span>
              <span class="rounded-full bg-ok/15 px-2 py-0.5 text-[10px] font-medium text-ok">隐私加固</span>
              <span class="rounded bg-warn/15 px-1.5 py-0.5 text-[10px] text-warn">需管理员</span>
            </div>
            <p class="text-[12px] text-ink-muted">通过微软官方组策略将诊断数据收集降至最低档（可随时一键还原）。</p>
            {#if !isSimple}
              <div class="font-mono text-[10.5px] text-ink-subtle">HKLM\SOFTWARE\Policies\Microsoft\Windows\DataCollection\AllowTelemetry</div>
            {/if}
          </div>
          <div class="flex shrink-0 items-center gap-2.5">
            <span class="hidden text-[11.5px] sm:inline {secData.policyTweaks.telemetryMinimal ? 'text-accent' : 'text-ink-subtle'}">
              {secData.policyTweaks.telemetryMinimal ? '已最小化' : '系统默认'}
            </span>
            <button
              type="button"
              role="switch"
              aria-checked={secData.policyTweaks.telemetryMinimal}
              aria-label="将 Windows 诊断遥测上报降至最低"
              disabled={anySwitchBusy}
              onclick={() => secData && void togglePolicyTweak('telemetryMinimal', !secData.policyTweaks.telemetryMinimal)}
              class="relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors disabled:opacity-50 cursor-pointer {secData.policyTweaks.telemetryMinimal ? 'bg-accent' : 'bg-border-strong'}"
            >
              <span class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform {secData.policyTweaks.telemetryMinimal ? 'translate-x-5.5' : 'translate-x-0.5'}"></span>
            </button>
          </div>
        </div>

        <div class="flex items-center justify-between gap-4 bg-surface/35 px-5 py-3.5 hover:bg-panel-alt/60">
          <div class="space-y-0.5">
            <div class="flex flex-wrap items-center gap-1.5">
              <span class="text-[13.5px] font-semibold text-ink">禁止插硬件时自动安装厂商 App</span>
              <span class="rounded-full bg-accent-soft px-2 py-0.5 text-[10px] font-medium text-accent">防全家桶</span>
              <span class="rounded bg-warn/15 px-1.5 py-0.5 text-[10px] text-warn">需管理员</span>
            </div>
            <p class="text-[12px] text-ink-muted">关闭 Device Metadata 联网下载，防止插入鼠标、打印机或主板驱动更新时自动弹出厂商推广软件。</p>
            {#if !isSimple}
              <div class="font-mono text-[10.5px] text-ink-subtle">HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Device Metadata\PreventDeviceMetadataFromNetwork</div>
            {/if}
          </div>
          <div class="flex shrink-0 items-center gap-2.5">
            <span class="hidden text-[11.5px] sm:inline {secData.policyTweaks.deviceMetadataBlocked ? 'text-accent' : 'text-ink-subtle'}">
              {secData.policyTweaks.deviceMetadataBlocked ? '已禁止' : '允许默认'}
            </span>
            <button
              type="button"
              role="switch"
              aria-checked={secData.policyTweaks.deviceMetadataBlocked}
              aria-label="禁止插硬件时自动安装厂商 App"
              disabled={anySwitchBusy}
              onclick={() => secData && void togglePolicyTweak('deviceMetadataBlocked', !secData.policyTweaks.deviceMetadataBlocked)}
              class="relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors disabled:opacity-50 cursor-pointer {secData.policyTweaks.deviceMetadataBlocked ? 'bg-accent' : 'bg-border-strong'}"
            >
              <span class="inline-block h-4.5 w-4.5 transform rounded-full bg-white shadow-xs transition-transform {secData.policyTweaks.deviceMetadataBlocked ? 'translate-x-5.5' : 'translate-x-0.5'}"></span>
            </button>
          </div>
        </div>
      </div>
    </section>

    <!-- 3. Screen Lock & UAC Level -->
    <div class="grid grid-cols-1 gap-4 lg:grid-cols-3">
      <section class="rounded-xl border border-border bg-panel p-5 space-y-3">
        <div class="flex items-center gap-2">
          <Lock size={16} class="text-accent" />
          <h3 class="text-[14px] font-semibold text-ink">离开自动锁屏</h3>
        </div>
        <p class="text-[12px] text-ink-subtle">
          睡眠唤醒需要密码：<strong>{secData.login.requirePasswordOnWake ? '已开启' : '已关闭'}</strong>
          （可在<button type="button" onclick={() => appStore.navigate('power')} class="mx-0.5 text-accent underline cursor-pointer">电源页</button>修改）。
        </p>
        <div class="space-y-1.5 pt-1 text-[12px]">
          <label class="block text-ink-muted" for="sl-mins">空闲多久后触发屏保锁屏</label>
          <select id="sl-mins" bind:value={screenLockMins} class="w-full rounded-lg border border-border bg-surface px-2.5 py-1.5 text-ink outline-none">
            {#if isCustomLockMins}
              <option value={screenLockMins}>自定义（{screenLockMins} 分钟）</option>
            {/if}
            {#each lockPresets as lp}
              <option value={lp.mins}>{lp.label}</option>
            {/each}
          </select>
        </div>
        <button
          type="button"
          onclick={() => void saveScreenLock()}
          disabled={screenLockSaving || !!appStore.busyLabel}
          class="w-full rounded-lg border border-border bg-panel-alt px-3 py-1.5 text-[12px] font-medium text-ink hover:border-accent disabled:opacity-50 cursor-pointer"
        >
          {screenLockSaving ? '保存中…' : '保存锁屏时间'}
        </button>
      </section>

      <section class="rounded-xl border border-border bg-panel p-5 space-y-3 lg:col-span-2">
        <div class="flex items-center justify-between gap-2">
          <div class="flex items-center gap-2">
            <Shield size={16} class="text-accent" />
            <h3 class="text-[14px] font-semibold text-ink">
              {isSimple ? '系统管理员弹窗保护等级' : 'UAC 用户账户控制等级'}
            </h3>
          </div>
          {#if !isSimple}
            <span class="font-mono text-[11px] text-ink-subtle">
              Consent={secData.uac.consentPromptAdmin} · SecureDesktop={secData.uac.promptOnSecureDesktop}
            </span>
          {/if}
        </div>
        <div class="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
          {#each uacLevels as u (u.level)}
            {@const cur = secData.uac.level === u.level}
            <button
              type="button"
              onclick={() => {
                if (cur) return;
                if (u.level === 0) confirmUacLevel = 0;
                else void setUacLevel(u.level);
              }}
              disabled={!!appStore.busyLabel}
              class="rounded-xl border p-3 text-left transition-all disabled:opacity-50 cursor-pointer {cur
                ? 'border-accent bg-accent-soft ring-1 ring-accent/25'
                : 'border-border bg-panel-alt hover:border-border-strong'}"
            >
              <div class="flex items-center justify-between gap-2">
                <span class="text-[12.5px] font-semibold text-ink">{u.title}</span>
                <span class="shrink-0 rounded-full px-2 py-0.5 text-[10px] font-medium {cur ? 'bg-accent text-accent-ink' : u.badgeCls}">
                  {cur ? '当前' : u.badge}
                </span>
              </div>
              <p class="mt-1 text-[11px] leading-relaxed text-ink-subtle">{u.desc}</p>
            </button>
          {/each}
        </div>

        {#if confirmUacLevel === 0}
          <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-danger/45 bg-danger/10 px-3.5 py-2.5 text-[12px]">
            <div class="flex items-center gap-2 text-ink">
              <ShieldAlert size={15} class="shrink-0 text-danger" />
              <span><strong>高风险提醒：</strong>关闭所有管理员确认弹窗会显著降低系统安全性，确定要设为「从不通知」吗？</span>
            </div>
            <div class="flex gap-2">
              <button type="button" onclick={() => (confirmUacLevel = null)} class="rounded border border-border bg-panel px-2.5 py-1 text-[11.5px] cursor-pointer">保持安全</button>
              <button type="button" onclick={() => void setUacLevel(0)} class="rounded bg-danger px-2.5 py-1 text-[11.5px] font-medium text-white cursor-pointer">仍要关闭</button>
            </div>
          </div>
        {/if}
      </section>
    </div>

    <!-- 4. Microsoft Defender Exclusion Folders -->
    <section bind:this={defenderEl} class="rounded-xl border border-border bg-panel p-5 space-y-3.5">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <div class="space-y-0.5">
          <div class="flex items-center gap-2">
            <ShieldCheck size={16} class="text-accent" />
            <h3 class="text-[14.5px] font-semibold text-ink">
              {isSimple ? 'Windows 杀毒软件白名单目录（防编译卡顿）' : 'Microsoft Defender 排除目录管理'}
            </h3>
            {#if secData.defender.realTimeEnabled !== null}
              <span class="rounded-full px-2 py-0.5 text-[10px] font-medium {secData.defender.realTimeEnabled ? 'bg-ok/15 text-ok' : 'bg-warn/15 text-warn'}">
                实时防护：{secData.defender.realTimeEnabled ? '运行中' : '未开启'}
              </span>
            {/if}
          </div>
          <p class="text-[12px] text-ink-subtle">
            可以把自己信任的代码仓库或编译缓存文件夹加入白名单以提速；已内置安全锁，禁止排除整个盘符（如 <code class="font-mono">C:\</code>）或系统目录。
          </p>
        </div>
        <button type="button" onclick={() => void loadDefenderElevated()} disabled={!!appStore.busyLabel} class="rounded-lg border border-border bg-panel-alt px-3 py-1.5 text-[12px] font-medium text-ink hover:border-accent/50 disabled:opacity-50 cursor-pointer">
          {isSimple ? '授权查看当前白名单' : '提权刷新列表 (UAC)'}
        </button>
      </div>

      <div class="flex flex-wrap gap-2">
        <input
          bind:value={newExclPath}
          placeholder="粘贴文件夹完整路径，例如 D:\Projects 或 C:\Users\YourName\.cargo\registry"
          class="min-w-64 flex-1 rounded-lg border border-border bg-surface px-3 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent"
        />
        <button
          type="button"
          onclick={() => void pickDefenderFolder()}
          disabled={!!appStore.busyLabel}
          class="flex items-center gap-1.5 rounded-lg border border-border bg-panel-alt px-3 py-1.5 text-[12px] font-medium text-ink hover:border-accent disabled:opacity-50 cursor-pointer"
        >
          <FolderOpen size={14} /><span>浏览…</span>
        </button>
        <button type="button" onclick={() => void modifyDefenderExcl('add', newExclPath)} disabled={!!appStore.busyLabel} class="flex items-center gap-1.5 rounded-lg bg-accent px-3.5 py-1.5 text-[12px] font-medium text-accent-ink disabled:opacity-50 cursor-pointer">
          <FolderPlus size={14} /><span>加入白名单</span>
        </button>
      </div>

      {#if recExcls.length > 0}
        <div class="rounded-lg border border-border bg-surface/50 p-3 space-y-2">
          <div class="flex flex-wrap items-center justify-between gap-2">
            <span class="text-[12px] font-medium text-ink">
              本机已检测到的常用编译 / 包缓存目录（一键加入白名单）
            </span>
            <span class="text-[10.5px] text-ink-subtle">仅展示当前电脑实际存在的目录；也可点「浏览…」添加代码工作区</span>
          </div>
          <div class="grid gap-2 sm:grid-cols-2">
            {#each recExcls as r (r.id)}
              <div class="flex items-center justify-between gap-2 rounded-lg border border-border bg-panel px-3 py-2 text-[11.5px]">
                <div class="min-w-0">
                  <div class="font-medium text-ink">{r.label}</div>
                  <div class="truncate font-mono text-[10.5px] text-ink-subtle" title={r.path}>{r.path}</div>
                  {#if !isSimple}
                    <div class="truncate text-[10px] text-ink-subtle">{r.desc}</div>
                  {/if}
                </div>
                {#if r.alreadyExcluded}
                  <span class="inline-flex shrink-0 items-center gap-1 rounded-full bg-ok/15 px-2 py-0.5 text-[10.5px] font-medium text-ok">
                    <Check size={11} /> 已排除
                  </span>
                {:else}
                  <button
                    type="button"
                    disabled={!!appStore.busyLabel}
                    onclick={() => void modifyDefenderExcl('add', r.path)}
                    class="shrink-0 rounded-md border border-accent/40 bg-accent-soft px-2.5 py-1 text-[11px] font-medium text-accent hover:bg-accent hover:text-white disabled:opacity-45 cursor-pointer"
                  >
                    + 加入
                  </button>
                {/if}
              </div>
            {/each}
          </div>
        </div>
      {/if}

      {#if secData.defender.exclusionPaths.length > 0}
        <div class="divide-y divide-border rounded-xl border border-border">
          {#each secData.defender.exclusionPaths as p (p)}
            <div class="flex items-center justify-between gap-3 px-4 py-2 text-[12px]">
              <span class="truncate font-mono text-ink">{p}</span>
              <button
                type="button"
                disabled={!!appStore.busyLabel}
                onclick={() => void modifyDefenderExcl('remove', p)}
                class="shrink-0 text-ink-subtle hover:text-danger disabled:opacity-40 cursor-pointer"
                title="移除"
              >
                <Trash2 size={13} />
              </button>
            </div>
          {/each}
        </div>
      {:else if secData.defender.note}
        <div class="rounded-lg border border-border bg-surface/60 px-3.5 py-2.5 text-[12px] text-ink-subtle">
          {secData.defender.note}
        </div>
      {/if}
    </section>

    <div bind:this={certEl}>
      <CertBlockerPanel />
    </div>

    {#if isSimple}
      <div class="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-dashed border-border bg-surface/50 px-4 py-3 text-[12px] text-ink-subtle">
        <span>已自动隐藏 UAC 底层注册表数值与组策略技术标记；不确定某项作用时保持「最推荐」即可。</span>
        <button type="button" onclick={() => void appStore.setUiMode('expert')} class="shrink-0 font-medium text-accent hover:underline cursor-pointer">
          需要时点此切换到专业模式 →
        </button>
      </div>
    {/if}
  {/if}
</div>
{/if}
