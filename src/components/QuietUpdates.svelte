<script lang="ts">
  import { appStore as app } from '../lib/stores/app.svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { ShieldCheck } from 'lucide-svelte';

  let { prompt = false }: { prompt?: boolean } = $props();
  let busy = $state(false);
  const en = $derived(app.settings.language === 'en-US');
  const label = (zh: string, english: string) => en ? english : zh;
  const active = $derived(app.quiet?.authorized === true);
  const lastCheck = $derived(app.quiet?.lastCheck
    ? new Date(app.quiet.lastCheck * 1000).toLocaleString(en ? 'en-US' : 'zh-CN', {
      month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit',
    }) : '');
  const summary = $derived.by(() => {
    if (!active && app.quiet?.managed) return label('已暂停后台检查和自动更新。你仍然可以查看发布说明。', 'Automatic checks and updates are paused. You can still view release notes.');
    if (!active) return label('自动从 GitHub 获取正式版，核对 WinDeck 项目签名和更新清单。等你操作结束再切换，无需重启。', 'Check both the WinDeck project signature and update manifest for GitHub releases. Switch between tasks without a restart.');
    if (app.quiet?.phase === 'scheduleError') return label(
      '无法读取检查计划，已暂停自动检查。请重新选择间隔或修复安装。',
      'Automatic checks paused. Choose another interval or repair the installation to restore the schedule.');
    if (!app.settings.autoCheckUpdates && !['checking', 'waiting', 'observing', 'rolledBack'].includes(app.quiet?.phase ?? '')) {
      return label('已关闭 WinDeck 自动检查。选择一个间隔即可恢复。', 'WinDeck checks are off. Choose an interval to resume.');
    }
    if (app.quiet?.portableInstall && !app.quiet.retryRequired) return label(
      '便携版会保留原文件。安装完整版本后即可继续接收自动更新。',
      'Install the full edition to continue automatic updates. Your portable file will be kept.');
    if (app.quiet?.retryRequired) return label('已保留当前版本。继续更新需要 Windows 授权。', 'Your version is unchanged. Windows permission is needed to continue.');
    switch (app.quiet?.phase) {
      case 'checking': return label('正在后台验证更新，可以继续使用。', 'Checking in the background. You can keep working.');
      case 'waiting': return label('新版已就绪，正在等当前操作完成。', 'Ready to update after your current work.');
      case 'offline': return label('暂时无法验证更新。将保留当前版本并自动重试。', 'Update unavailable. Keeping this version and retrying later.');
      case 'observing': return label('新版已接手，正在检查运行状态。', 'Checking the new session.');
      case 'rolledBack': return label('新版未通过运行检查，已保留可用版本。将跳过这次更新。', 'The new session failed its health check. This release will be skipped.');
      default: return lastCheck
        ? label(`上次成功检查于 ${lastCheck}。下次更新会在空闲时自动切换。`, `Last checked ${lastCheck}. Updates apply automatically between tasks.`)
        : label('仅自动应用已验证的正式版。异常时返回上一可用版本。', 'Verified stable releases only. Failed handoffs restore the last working version.');
    }
  });

  async function retry() {
    busy = true;
    try { await invoke('quietshift_retry'); await app.readQuiet(); }
    catch { app.pushToast('warn', label('请稍后再试。', 'Try again later.')); }
    finally { busy = false; }
  }

  async function choose(value: boolean) {
    busy = true;
    try { await app.chooseQuiet(value); }
    finally { busy = false; }
  }
</script>

{#if app.quiet?.available && (prompt ? app.settings.autoCheckUpdates && app.quiet.choice === null : app.settings.autoCheckUpdates || app.quiet.managed)}
  <div class="flex flex-wrap items-center gap-3 {prompt ? 'border-b border-border bg-accent-soft px-5 py-3' : 'py-1'}">
    <ShieldCheck class="shrink-0 text-accent" size={17} />
    <div class="min-w-48 flex-1">
      <div class="text-[13px] font-semibold text-ink">{label('QuietShift 无感更新', 'QuietShift automatic updates')}</div>
      <div class="mt-0.5 text-[12px] text-ink-muted" aria-live="polite">{summary}</div>
      <div class="mt-0.5 text-[12px] text-ink-muted">{label(
        '安装版会验证并运行签名的更新组件。安装或更新管理功能时，Windows 可能会请求授权。',
        'WinDeck verifies signed components. Windows may ask for permission to install or update management features.'
      )}</div>
      {#if !prompt && app.quiet.enabled && (app.quiet.retryRequired || app.quiet.portableInstall)}
        <button class="mt-1 text-xs text-accent hover:underline" disabled={busy} onclick={retry}>
          {app.quiet.retryRequired ? label('重试更新', 'Retry update') : label('安装完整版本并保留设置', 'Install the full edition and keep settings')}
        </button>
      {/if}
    </div>
    {#if prompt}
      <button class="rounded-lg px-3 py-1.5 text-[12px] text-ink-muted hover:bg-panel" disabled={busy} onclick={() => choose(false)}>{label('沿用原设置', 'Keep current settings')}</button>
      <button class="rounded-lg bg-accent px-3 py-1.5 text-[12px] font-semibold text-white" disabled={busy} onclick={() => choose(true)}>{label('启用自动更新', 'Enable automatic updates')}</button>
    {:else}
      <button role="switch" aria-label={label('自动更新', 'Automatic updates')} aria-checked={active} disabled={busy} onclick={() => choose(!active)}
        class="relative inline-flex h-5.5 w-10 shrink-0 items-center rounded-full {active ? 'bg-accent' : 'bg-border-strong'}">
        <span class="size-4 rounded-full bg-white shadow-xs {active ? 'translate-x-5' : 'translate-x-1'}"></span>
      </button>
    {/if}
  </div>
{/if}
