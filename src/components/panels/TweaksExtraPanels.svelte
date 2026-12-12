<script lang="ts">
  import { onMount } from 'svelte';
  import {
    Download,
    Lock,
    MousePointer2,
    Pencil,
    Plus,
    RefreshCw,
    Trash2,
    Variable,
  } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { appStore } from '../../lib/stores/app.svelte';
  import type { ContextMenuItem, ContextMenuMode, EnvVarEntry } from '../../lib/types';

  const PROTECTED_SYSTEM_VARS = new Set([
    'path',
    'comspec',
    'os',
    'pathext',
    'windir',
    'systemroot',
    'number_of_processors',
    'processor_architecture',
    'temp',
    'tmp',
  ]);
  const PROTECTED_USER_VARS = new Set(['path', 'temp', 'tmp']);
  const ALWAYS_EXPAND_VARS = new Set(['path', 'temp', 'tmp', 'comspec', 'psmodulepath']);

  function isProtectedEnvVar(v: EnvVarEntry): boolean {
    const lower = v.name.trim().toLowerCase();
    return v.scope === 'system'
      ? PROTECTED_SYSTEM_VARS.has(lower)
      : PROTECTED_USER_VARS.has(lower);
  }

  function mustForceExpandSz(name: string, value: string): boolean {
    return value.includes('%') || ALWAYS_EXPAND_VARS.has(name.trim().toLowerCase());
  }

  interface Props {
    mode: 'env' | 'context';
  }

  let { mode }: Props = $props();
  let isSimple = $derived(appStore.settings.uiMode === 'simple');

  // Full Env Vars
  let envVars = $state<EnvVarEntry[]>([]);
  let envLoading = $state(false);
  let envScope = $state<'all' | 'user' | 'system'>('all');
  let envQuery = $state('');
  let showEnvForm = $state(false);
  let formScope = $state<'user' | 'system'>('user');
  let formName = $state('');
  let formValue = $state('');
  let formExpand = $state(false);
  let formEditing = $state(false);
  let forceExpand = $derived(mustForceExpandSz(formName, formValue));
  let busy = $state(false);

  // Context Menu Manager
  let ctxItems = $state<ContextMenuItem[]>([]);
  let ctxLoading = $state(false);
  let ctxGroup = $state('all');
  let ctxQuery = $state('');
  let showSystemCtx = $state(false);

  let filteredEnv = $derived.by(() => {
    const q = envQuery.trim().toLowerCase();
    return envVars.filter((v) => {
      if (envScope !== 'all' && v.scope !== envScope) return false;
      if (!q) return true;
      return v.name.toLowerCase().includes(q) || v.value.toLowerCase().includes(q);
    });
  });

  let filteredCtx = $derived.by(() => {
    const q = ctxQuery.trim().toLowerCase();
    return ctxItems.filter((c) => {
      if (!showSystemCtx && c.isSystemBuiltin && ctxGroup !== 'winx') return false;
      if (ctxGroup !== 'all' && c.group !== ctxGroup) return false;
      if (!q) return true;
      return (
        c.label.toLowerCase().includes(q) ||
        c.groupLabel.toLowerCase().includes(q) ||
        c.command.toLowerCase().includes(q)
      );
    });
  });

  $effect(() => {
    if (!appStore.inTauri) return;
    if (mode === 'env' && envVars.length === 0 && !envLoading) void loadEnv();
    if (mode === 'context' && ctxItems.length === 0 && !ctxLoading) void loadCtx();
  });

  onMount(() => {
    if (!appStore.inTauri) return;
    if (mode === 'env') void loadEnv();
    else void loadCtx();
  });

  async function loadEnv() {
    envLoading = true;
    try {
      envVars = await api.listAllEnvVars();
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      envLoading = false;
    }
  }

  function openNewEnv(scope: 'user' | 'system' = 'user') {
    formEditing = false;
    formScope = scope;
    formName = '';
    formValue = '';
    formExpand = false;
    showEnvForm = true;
  }

  function openEditEnv(v: EnvVarEntry) {
    formEditing = true;
    formScope = v.scope === 'system' ? 'system' : 'user';
    formName = v.name;
    formValue = v.value;
    formExpand = v.isExpandSz;
    showEnvForm = true;
  }

  async function saveEnv() {
    busy = true;
    try {
      const effectiveExpand = formExpand || mustForceExpandSz(formName, formValue);
      const res = await api.executeAction('tweaks.env.set', {
        scope: formScope,
        name: formName,
        value: formValue,
        isExpandSz: effectiveExpand,
      });
      appStore.pushToast('ok', res.message);
      showEnvForm = false;
      await Promise.all([loadEnv(), appStore.refreshElevation(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      busy = false;
    }
  }

  async function deleteEnv(v: EnvVarEntry) {
    busy = true;
    try {
      const res = await api.executeAction('tweaks.env.delete', {
        scope: v.scope,
        name: v.name,
      });
      appStore.pushToast('ok', res.message);
      await Promise.all([loadEnv(), appStore.refreshElevation(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      busy = false;
    }
  }

  function exportEnvJson() {
    const json = JSON.stringify(
      { exportedAt: new Date().toISOString(), variables: envVars },
      null,
      2,
    );
    const blob = new Blob([json], { type: 'application/json' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = `env-backup-${new Date().toISOString().slice(0, 10)}.json`;
    a.click();
    URL.revokeObjectURL(url);
    appStore.pushToast('ok', '已导出全部环境变量 JSON 备份');
  }

  async function loadCtx() {
    ctxLoading = true;
    try {
      ctxItems = await api.listContextMenuItems();
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      ctxLoading = false;
    }
  }

  async function setCtxMode(item: ContextMenuItem, targetMode: ContextMenuMode) {
    if (item.locked || busy || item.mode === targetMode) return;
    busy = true;
    try {
      const res = await api.executeAction('tweaks.context_menu.toggle', {
        id: item.id,
        label: item.label,
        mode: targetMode,
      });
      appStore.pushToast('ok', res.message);
      await Promise.all([loadCtx(), appStore.refreshElevation(), appStore.refreshAudits()]);
    } catch (err) {
      appStore.pushToast('error', formatApiError(err));
    } finally {
      busy = false;
    }
  }
</script>

{#if mode === 'env'}
  <div class="rounded-xl border border-border bg-panel p-4 space-y-3">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div>
        <h3 class="flex items-center gap-2 text-[14px] font-semibold text-ink">
          <Variable size={15} class="text-accent" />
          全量环境变量管理（{envVars.length} 项）
        </h3>
        <p class="text-[12px] text-ink-subtle">
          除了上方的 PATH 专用可视化编辑器外，这里可管理全部用户/系统环境变量（如 JAVA_HOME、HTTP_PROXY 等），改前自动备份快照可一键回滚。
        </p>
      </div>
      <div class="flex flex-wrap items-center gap-1.5">
        <button
          type="button"
          onclick={exportEnvJson}
          disabled={envVars.length === 0}
          class="flex items-center gap-1 rounded-lg border border-border bg-surface px-2.5 py-1.5 text-[12px] text-ink-muted hover:text-ink cursor-pointer"
        >
          <Download size={13} /> 导出备份
        </button>
        <button
          type="button"
          onclick={() => openNewEnv('user')}
          class="flex items-center gap-1 rounded-lg bg-accent px-3 py-1.5 text-[12px] font-medium text-white hover:opacity-90 cursor-pointer"
        >
          <Plus size={13} /> 新增变量
        </button>
        <button
          type="button"
          onclick={loadEnv}
          disabled={envLoading}
          class="rounded-lg border border-border bg-surface p-1.5 text-ink-muted hover:text-ink cursor-pointer"
        >
          <RefreshCw size={13.5} class={envLoading ? 'animate-spin' : ''} />
        </button>
      </div>
    </div>

    {#if showEnvForm}
      <div class="rounded-xl border border-accent/40 bg-surface/70 p-3.5 space-y-2.5">
        <div class="text-[13px] font-semibold text-ink">
          {formEditing ? `编辑环境变量：${formName}` : '新增环境变量'}
        </div>
        <div class="grid gap-2 sm:grid-cols-3">
          <select
            bind:value={formScope}
            disabled={formEditing}
            class="rounded-lg border border-border bg-panel px-2.5 py-1.5 text-[12.5px] text-ink disabled:opacity-60"
          >
            <option value="user">当前用户（无需管理员）</option>
            <option value="system">系统全局（需管理员）</option>
          </select>
          <input
            bind:value={formName}
            disabled={formEditing}
            type="text"
            placeholder="变量名（如 JAVA_HOME）"
            class="sm:col-span-2 rounded-lg border border-border bg-panel px-3 py-1.5 font-mono text-[12.5px] text-ink outline-none focus:border-accent disabled:opacity-60"
          />
        </div>
        <textarea
          bind:value={formValue}
          rows="2"
          placeholder="变量值（包含 %VAR% 引用时建议勾选下方可扩展字符串）"
          class="w-full rounded-lg border border-border bg-panel px-3 py-1.5 font-mono text-[12px] text-ink outline-none focus:border-accent"
        ></textarea>
        <div class="flex flex-wrap items-center justify-between gap-2">
          <label class="flex items-center gap-2 text-[12px] text-ink-muted cursor-pointer">
            <input
              type="checkbox"
              checked={formExpand || forceExpand}
              disabled={forceExpand}
              onchange={(e) => (formExpand = e.currentTarget.checked)}
              class="h-3.5 w-3.5 accent-accent"
            />
            <span>可扩展字符串（REG_EXPAND_SZ，含 % 或系统路径变量自动强制启用）</span>
          </label>
          <div class="flex gap-2">
            <button
              type="button"
              onclick={() => (showEnvForm = false)}
              class="rounded-lg border border-border bg-panel px-3 py-1 text-[12px] text-ink-muted cursor-pointer"
            >
              取消
            </button>
            <button
              type="button"
              onclick={saveEnv}
              disabled={busy || !formName.trim()}
              class="rounded-lg bg-accent px-3.5 py-1 text-[12px] font-medium text-white disabled:opacity-40 cursor-pointer"
            >
              保存并广播刷新
            </button>
          </div>
        </div>
      </div>
    {/if}

    <div class="flex flex-wrap items-center justify-between gap-2">
      <div class="flex gap-1 rounded-lg border border-border bg-surface p-0.5 text-[12px]">
        {#each [['all', '全部'], ['user', '用户变量'], ['system', '系统变量']] as [val, lbl]}
          <button
            type="button"
            onclick={() => (envScope = val as 'all' | 'user' | 'system')}
            class="rounded-md px-2.5 py-1 cursor-pointer {envScope === val
              ? 'bg-panel font-medium text-ink shadow-2xs'
              : 'text-ink-subtle'}"
          >
            {lbl}
          </button>
        {/each}
      </div>
      <input
        bind:value={envQuery}
        type="text"
        placeholder="搜索变量名或值…"
        class="w-52 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12px] text-ink outline-none focus:border-accent"
      />
    </div>

    <div class="max-h-96 overflow-y-auto divide-y divide-border rounded-lg border border-border">
      {#each filteredEnv as v (`${v.scope}:${v.name}`)}
        <div class="flex items-start justify-between gap-3 px-3.5 py-2.5 hover:bg-surface/60">
          <div class="min-w-0 flex-1 space-y-0.5">
            <div class="flex flex-wrap items-center gap-1.5">
              <code class="font-mono text-[12.5px] font-semibold text-ink">{v.name}</code>
              <span
                class="rounded px-1.5 py-0.5 text-[10px] font-medium {v.scope === 'system'
                  ? 'bg-warn/15 text-warn'
                  : 'bg-accent-soft text-accent'}"
              >
                {v.scope === 'system' ? '系统' : '用户'}
              </span>
              {#if v.overridesSystem}
                <span class="rounded bg-danger/15 px-1.5 py-0.5 text-[10px] text-danger">覆盖同名系统变量</span>
              {/if}
              {#if !isSimple && v.isExpandSz}
                <span class="rounded bg-surface px-1.5 py-0.5 font-mono text-[10px] text-ink-subtle ring-1 ring-border">
                  EXPAND_SZ
                </span>
              {/if}
            </div>
            <div class="break-all font-mono text-[11.5px] text-ink-muted line-clamp-2">{v.value}</div>
          </div>
          <div class="flex shrink-0 items-center gap-1">
            <button
              type="button"
              onclick={() => openEditEnv(v)}
              class="rounded p-1.5 text-ink-muted hover:bg-surface hover:text-accent cursor-pointer"
              title="编辑"
            >
              <Pencil size={13} />
            </button>
            {#if !isProtectedEnvVar(v)}
              <button
                type="button"
                onclick={() => void deleteEnv(v)}
                disabled={busy}
                class="rounded p-1.5 text-ink-subtle hover:bg-danger/10 hover:text-danger cursor-pointer"
                title="删除（支持回滚）"
              >
                <Trash2 size={13} />
              </button>
            {/if}
          </div>
        </div>
      {/each}
    </div>
  </div>
{:else}
  <!-- Context Menu Manager -->
  <div class="rounded-xl border border-border bg-panel p-4 space-y-3">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div>
        <h3 class="flex items-center gap-2 text-[14px] font-semibold text-ink">
          <MousePointer2 size={15} class="text-accent" />
          完整右键菜单管理（{ctxItems.length} 项）
        </h3>
        <p class="text-[12px] text-ink-subtle">
          覆盖文件右键、文件夹右键、空白处、磁盘、发送到（SendTo）与 Win+X 开始右键菜单。全部采用<strong>软禁用</strong>，不删除原注册表项，随时一键恢复。
        </p>
      </div>
      <button
        type="button"
        onclick={loadCtx}
        disabled={ctxLoading}
        class="flex items-center gap-1 rounded-lg border border-border bg-surface px-3 py-1.5 text-[12px] text-ink hover:border-border-strong cursor-pointer"
      >
        <RefreshCw size={13} class={ctxLoading ? 'animate-spin' : ''} />
        <span>重新扫描</span>
      </button>
    </div>

    <div class="flex flex-wrap items-center justify-between gap-2">
      <div class="flex flex-wrap gap-1 rounded-lg border border-border bg-surface p-0.5 text-[11.5px]">
        {#each [
          ['all', '全部'],
          ['file', '文件'],
          ['folder', '文件夹'],
          ['background', '空白处'],
          ['desktop', '桌面'],
          ['sendto', '发送到'],
          ['winx', 'Win+X'],
        ] as [gid, lbl]}
          <button
            type="button"
            onclick={() => (ctxGroup = gid)}
            class="rounded-md px-2 py-1 cursor-pointer {ctxGroup === gid
              ? 'bg-panel font-medium text-ink shadow-2xs'
              : 'text-ink-subtle'}"
          >
            {lbl}
          </button>
        {/each}
      </div>
      <div class="flex items-center gap-2">
        <label class="flex items-center gap-1.5 text-[12px] text-ink-muted cursor-pointer">
          <input type="checkbox" bind:checked={showSystemCtx} class="h-3.5 w-3.5 accent-accent" />
          <span>显示系统内置项</span>
        </label>
        <input
          bind:value={ctxQuery}
          type="text"
          placeholder="搜索菜单名…"
          class="w-40 rounded-lg border border-border bg-surface px-2.5 py-1 text-[12px] text-ink outline-none focus:border-accent"
        />
      </div>
    </div>

    {#if ctxLoading && ctxItems.length === 0}
      <div class="py-10 text-center text-[13px] text-ink-subtle">正在扫描右键菜单注册表与 SendTo / WinX…</div>
    {:else if filteredCtx.length === 0}
      <div class="rounded-lg border border-dashed border-border py-10 text-center text-[13px] text-ink-subtle">
        当前筛选下暂无条目（可勾选「显示系统内置项」查看更多）。
      </div>
    {:else}
      <div class="max-h-[420px] overflow-y-auto divide-y divide-border rounded-lg border border-border">
        {#each filteredCtx as item (item.id)}
          <div class="flex flex-wrap items-center justify-between gap-3 px-3.5 py-2.5 {item.enabled ? '' : 'opacity-65 bg-surface/30'}">
            <div class="min-w-0 flex-1 space-y-0.5">
              <div class="flex flex-wrap items-center gap-1.5">
                <span class="text-[13px] font-medium text-ink">{item.label}</span>
                <span class="rounded bg-surface px-1.5 py-0.5 text-[10px] text-ink-subtle ring-1 ring-border">
                  {item.groupLabel}
                </span>
                {#if item.isSystemBuiltin}
                  <span class="rounded bg-warn/10 px-1.5 py-0.5 text-[10px] text-warn">系统内置</span>
                {/if}
                {#if item.requiresElevation && !isSimple}
                  <span class="rounded bg-surface px-1.5 py-0.5 text-[10px] text-ink-subtle">HKLM</span>
                {/if}
              </div>
              <p class="text-[11.5px] text-ink-subtle">{item.friendlyDesc}</p>
              {#if !isSimple && item.command}
                <div class="truncate font-mono text-[10.5px] text-ink-subtle">{item.command}</div>
              {/if}
            </div>
            {#if item.locked}
              <span
                title="系统核心基础右键项，已加锁防止误关"
                class="inline-flex shrink-0 items-center gap-1 rounded-full bg-surface px-2.5 py-1 text-[11px] text-ink-subtle ring-1 ring-border"
              >
                <Lock size={11} />
                <span>核心保护</span>
              </span>
            {:else if item.supportsShift}
              <div class="wd-seg inline-flex shrink-0 items-center rounded-lg p-0.5 text-[11px]" role="group" aria-label={`${item.label}显示模式`}>
                <button
                  type="button"
                  disabled={busy}
                  onclick={() => void setCtxMode(item, 'visible')}
                  class="rounded-[6px] px-2 py-1 font-medium cursor-pointer disabled:opacity-45 {item.mode === 'visible'
                    ? 'bg-ok text-white shadow-2xs'
                    : 'text-ink-subtle hover:text-ink'}"
                >
                  显示
                </button>
                <button
                  type="button"
                  disabled={busy}
                  onclick={() => void setCtxMode(item, 'shift')}
                  class="rounded-[6px] px-2 py-1 font-medium cursor-pointer disabled:opacity-45 {item.mode === 'shift'
                    ? 'bg-accent text-accent-ink shadow-2xs'
                    : 'text-ink-subtle hover:text-ink'}"
                >
                  Shift+右键
                </button>
                <button
                  type="button"
                  disabled={busy}
                  onclick={() => void setCtxMode(item, 'hidden')}
                  class="rounded-[6px] px-2 py-1 font-medium cursor-pointer disabled:opacity-45 {item.mode === 'hidden'
                    ? 'bg-danger/85 text-white shadow-2xs'
                    : 'text-ink-subtle hover:text-ink'}"
                >
                  隐藏
                </button>
              </div>
            {:else}
              <button
                type="button"
                onclick={() => void setCtxMode(item, item.enabled ? 'hidden' : 'visible')}
                disabled={busy}
                class="shrink-0 rounded-lg px-3 py-1 text-[12px] font-medium transition-colors cursor-pointer disabled:opacity-40 {item.enabled
                  ? 'border border-border bg-surface text-ink-muted hover:border-danger/50 hover:text-danger'
                  : 'bg-accent text-white hover:opacity-90'}"
              >
                {item.enabled ? '禁用' : '恢复启用'}
              </button>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </div>
{/if}
