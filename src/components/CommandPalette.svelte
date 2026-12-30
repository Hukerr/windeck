<script lang="ts">
  import { ChevronRight, ExternalLink, Search, Sparkles, X } from 'lucide-svelte';
  import { tick } from 'svelte';
  import { searchCommands } from '../lib/command-search';
  import { PALETTE_ITEMS, type PaletteItem } from '../lib/catalog';
  import {
    ADVANCED_NAV_ITEMS,
    getHubAllFeatures,
    PRIMARY_HUBS,
    QUICK_JUMP_SHORTCUTS,
    type FeatureIconId,
    type PrimaryHubId,
  } from '../lib/navigation';
  import { appStore } from '../lib/stores/app.svelte';
  import FeatureIcon from './FeatureIcon.svelte';
  import ModuleIcon from './ModuleIcon.svelte';

  interface RichPaletteItem extends Omit<PaletteItem, 'category'> {
    category: '功能分类' | '功能直达' | '高级与系统维护' | '我的外部工具' | '快捷操作' | '系统原生工具';
    hubId?: PrimaryHubId;
    fromHub?: PrimaryHubId;
    featureIcon?: FeatureIconId;
    featureIconBg?: string;
  }

  let query = $state('');
  let selectedIdx = $state(0);
  let inputEl = $state<HTMLInputElement | null>(null);

  const hubItems: RichPaletteItem[] = PRIMARY_HUBS.map((h) => ({
    id: `hub:${h.id}`,
    category: '功能分类',
    title: h.label,
    subtitle: h.shortDesc,
    keywords: [h.label, h.shortDesc, ...h.keywords],
    badge: `${getHubAllFeatures(h).length} 项`,
    hubId: h.id,
    featureIcon: h.icon,
    featureIconBg: h.gradient,
  }));

  const featureItems: RichPaletteItem[] = PRIMARY_HUBS.flatMap((h) =>
    getHubAllFeatures(h)
      .filter((f) => !f.secondaryAlias)
      .map<RichPaletteItem>((f) => ({
        id: f.id,
        category: '功能直达',
        title: f.title,
        subtitle: f.desc,
        keywords: [f.title, f.desc, h.label, f.route, f.tab ?? '', ...f.keywords],
        badge: h.label,
        route: f.route,
        tab: f.tab ?? undefined,
        fromHub: h.id,
        featureIcon: f.icon,
        featureIconBg: f.iconBg,
      })),
  );

  const advancedItems: RichPaletteItem[] = ADVANCED_NAV_ITEMS.map((adv) => ({
    id: adv.id,
    category: '高级与系统维护',
    title: adv.label,
    subtitle: adv.desc,
    keywords: [adv.label, adv.desc, adv.route, adv.tab ?? '', '高级', '维护', '后悔药', '回滚', '蓝屏'],
    badge: '维护',
    route: adv.route,
    tab: adv.tab ?? undefined,
    featureIcon: adv.icon,
    featureIconBg: adv.iconBg,
  }));

  const extraShortcutItems: RichPaletteItem[] = [
    {
      id: 'feat:health-check',
      category: '功能直达',
      title: '一键综合体检',
      subtitle: '按需并发扫描自启残留、缓存、旧驱动、硬盘健康、蓝屏与还原点',
      keywords: ['体检', '健康检查', '一键体检', '全面扫描', 'health'],
      badge: '首页',
      route: 'overview',
      tab: 'health',
      featureIcon: 'sparkles',
      featureIconBg: 'linear-gradient(180deg, #3b9eff 0%, #0071e3 100%)',
    },
    {
      id: 'feat:quietshift',
      category: '功能直达',
      title: 'WinDeck 自动更新',
      subtitle: '查看当前版本、后台更新状态和检查频率',
      keywords: ['QuietShift', '无感更新', '版本更新', '自动更新', 'automatic updates', 'update status'],
      badge: '设置',
      route: 'settings',
      tab: 'update',
      featureIcon: 'shield-check',
      featureIconBg: 'linear-gradient(180deg, #47bf86, #15805f)',
    },
    {
      id: 'feat:settings',
      category: '功能直达',
      title: '软件设置与语言切换',
      subtitle: '中英切换、托盘省内存、外观主题、悬浮球与自动更新提醒',
      keywords: ['设置', '语言', '中文', '英文', '主题', '更新', '托盘', 'settings', 'language'],
      badge: '设置',
      route: 'settings',
      featureIcon: 'wrench',
      featureIconBg: 'linear-gradient(180deg, #9ca3af 0%, #6b7280 100%)',
    },
  ];

  const diagnostics = featureItems.find(item => item.id === 'feat:net-diag');
  if (diagnostics) {
    featureItems.push(...[
      ['dns', 'DNS 延迟测试', '对比常用 DNS 服务的响应时间'],
      ['ip', '公网 IP 查询', '按需查询当前网络出口地址'],
      ['repair', '断网修复', '重新获取 IP 或重置网络协议栈'],
    ].map(([id, title, subtitle]) => ({
      ...diagnostics, id: 'feat:diag-' + id, tab: 'diag-' + id, title, subtitle, keywords: [title],
    })));
  }

  const actionAndNativeItems: RichPaletteItem[] = PALETTE_ITEMS.filter(
    (p) => p.category === '快捷操作' || p.category === '系统原生工具',
  ).map((p) => ({
    ...p,
    category: p.category as '快捷操作' | '系统原生工具',
  }));

  let allItems = $derived.by<RichPaletteItem[]>(() => {
    const extItems: RichPaletteItem[] = appStore.externalTools.map((t) => ({
      id: `ext:${t.id}`,
      category: '我的外部工具',
      title: t.name,
      subtitle: t.description || t.exePath,
      keywords: [t.name, t.category, t.description, t.exePath, '外部', '绿色', '便携'],
      badge: t.runAsAdmin ? '管理员启动' : t.category,
      externalToolId: t.id,
      featureIcon: 'box',
      featureIconBg: 'linear-gradient(180deg, #fbbf24 0%, #d97706 100%)',
    }));
    return [
      ...hubItems,
      ...extraShortcutItems,
      ...featureItems,
      ...extItems,
      ...advancedItems,
      ...actionAndNativeItems,
    ];
  });

  let filtered = $derived(searchCommands(allItems, query));
  let results = $state<HTMLElement>();
  function resetResults() {
    selectedIdx = 0;
    if (results) results.scrollTop = 0;
  }

  $effect(() => {
    if (appStore.paletteOpen) {
      const saved = appStore.paletteRestore;
      appStore.paletteRestore = null;
      query = saved?.query ?? '';
      selectedIdx = saved?.index ?? 0;
      void tick().then(() => {
        inputEl?.focus({ preventScroll: true });
        if (saved) {
          inputEl?.setSelectionRange(saved.start, saved.end, saved.direction);
          if (results) results.scrollTop = saved.scroll;
        }
      });
    }
  });

  $effect(() => {
    if (selectedIdx >= filtered.length) {
      selectedIdx = Math.max(0, filtered.length - 1);
    }
  });

  async function runItem(item: RichPaletteItem) {
    appStore.paletteOpen = false;
    if (item.hubId) {
      appStore.openHub(item.hubId);
      return;
    }
    if (item.externalToolId) {
      await appStore.launchExternalTool(item.externalToolId);
      return;
    }
    if (item.route) {
      appStore.navigate(item.route, item.tab ?? null, item.title, item.fromHub ?? null);
      return;
    }
    if (item.nativeTool) {
      await appStore.openNativeTool(item.nativeTool, item.title);
      return;
    }
    switch (item.action) {
      case 'awake_off':
        await appStore.setKeepAwake('off');
        break;
      case 'awake_sys':
        await appStore.setKeepAwake('system_only');
        break;
      case 'awake_disp':
        await appStore.setKeepAwake('system_and_display');
        break;
      case 'unlock_uac':
        await appStore.unlockElevation();
        break;
      case 'lock_uac':
        await appStore.lockElevation();
        break;
      case 'ping_uac':
        await appStore.pingElevation();
        break;
      case 'unlock_cursor':
        await appStore.unlockCursorNow();
        break;
      case 'tray_only':
        await appStore.minimizeToTrayOnly();
        break;
      case 'theme_toggle':
        await appStore.cycleTheme();
        break;
      case 'ui_mode_toggle':
        await appStore.setUiMode(appStore.settings.uiMode === 'simple' ? 'expert' : 'simple');
        break;
      case 'lang_toggle':
        await appStore.setLanguage(appStore.settings.language === 'en-US' ? 'zh-CN' : 'en-US');
        break;
    }
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      void tick().then(() => results?.querySelector('[data-selected="true"]')?.scrollIntoView({block: 'nearest'}));
    }
    if (e.key === 'Escape') {
      e.preventDefault();
      appStore.paletteOpen = false;
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      if (filtered.length > 0) selectedIdx = (selectedIdx + 1) % filtered.length;
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      if (filtered.length > 0) selectedIdx = (selectedIdx - 1 + filtered.length) % filtered.length;
    } else if (e.key === 'Enter' && e.target === inputEl) {
      e.preventDefault();
      const target = filtered[selectedIdx];
      if (target) void runItem(target);
    }
  }
</script>

{#if appStore.paletteOpen}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="fixed inset-0 z-50 flex items-start justify-center bg-black/40 px-4 pt-[10vh] backdrop-blur-[2px]"
    onclick={(e) => {
      if (e.target === e.currentTarget) appStore.paletteOpen = false;
    }}
    onkeydown={onKeydown}
  >
    <div
      class="dialog-in flex max-h-[72vh] w-full max-w-xl flex-col overflow-hidden rounded-2xl border border-border-strong shadow-2xl ring-1 ring-white/10 backdrop-blur-2xl"
      style="background-color: color-mix(in srgb, var(--bg-solid) 92%, transparent);"
      role="dialog"
      aria-modal="true"
      data-qs-palette
      data-index={selectedIdx}
      aria-label="全局功能搜索"
    >
      <div class="flex items-center gap-2.5 border-b border-border px-4 py-3">
        <Search size={16} class="shrink-0 text-ink-subtle" />
        <input
          data-qs-search
          bind:this={inputEl}
          bind:value={query}
          oninput={resetResults}
          type="text"
          placeholder="搜索功能、设置或工具：右键菜单、梯子流量、外设电量、C盘清理…"
          class="flex-1 bg-transparent text-[13.5px] text-ink outline-none placeholder:text-ink-subtle"
        />
        <button
          type="button"
          onclick={() => (appStore.paletteOpen = false)}
          class="rounded p-1 text-ink-subtle hover:bg-surface hover:text-ink cursor-pointer"
          aria-label="关闭搜索"
        >
          <X size={15} />
        </button>
      </div>

      <div data-qs-results bind:this={results} class="flex-1 overflow-y-auto p-2">
        {#if !query.trim()}
          <!-- High-Frequency Direct Feature Shortcuts -->
          <div class="mb-2 px-1 pt-1">
            <div class="mb-1.5 flex items-center gap-1.5 px-1.5 text-[10.5px] font-semibold tracking-wider text-ink-subtle">
              <span>常用直达</span>
            </div>
            <div class="grid grid-cols-2 gap-1.5">
              {#each QUICK_JUMP_SHORTCUTS as q (q.id)}
                <button
                  type="button"
                  onclick={() => {
                    appStore.paletteOpen = false;
                    appStore.navigate(q.route, q.tab, q.label);
                  }}
                  class="group flex items-center gap-2.5 rounded-xl border border-border bg-panel/75 px-2.5 py-2 text-left transition-colors hover:border-accent/45 hover:bg-accent-soft/60 cursor-pointer"
                >
                  <span
                    class="wd-mac-badge flex h-7 w-7 shrink-0 items-center justify-center rounded-[7px] text-white"
                    style="background: {q.iconBg};"
                    aria-hidden="true"
                  >
                    <FeatureIcon name={q.icon} size={13.5} />
                  </span>
                  <div class="min-w-0 flex-1">
                    <div class="truncate text-[12px] font-medium text-ink group-hover:text-accent">
                      {q.label}
                    </div>
                    <div class="truncate text-[10.5px] text-ink-subtle">{q.hint}</div>
                  </div>
                  <ChevronRight size={13} class="shrink-0 text-ink-subtle group-hover:text-accent" />
                </button>
              {/each}
            </div>
          </div>
        {/if}

        {#if filtered.length === 0}
          <div class="py-10 text-center text-[13px] text-ink-subtle">
            未找到匹配「{query}」的功能、操作或系统工具
          </div>
        {:else}
          {#each filtered as item, idx (item.id)}
            {@const showHeader = !query.trim() && (idx === 0 || filtered[idx - 1].category !== item.category)}
            {#if showHeader}
              <div class="px-2.5 pt-2.5 pb-1 text-[10.5px] font-semibold tracking-wider text-ink-subtle uppercase first:pt-1">
                {item.category}
              </div>
            {/if}
            {@const active = idx === selectedIdx}
            <button
              type="button"
              data-selected={active}
              onmousemove={() => (selectedIdx = idx)}
              onclick={() => void runItem(item)}
              class="flex w-full items-center gap-3 rounded-lg px-2.5 py-2 text-left transition-colors cursor-pointer {active
                ? 'bg-accent-soft text-ink'
                : 'text-ink-muted hover:bg-surface'}"
            >
              {#if item.featureIcon && item.featureIconBg}
                <div
                  class="wd-mac-badge flex h-7 w-7 shrink-0 items-center justify-center rounded-[7px] text-white"
                  style="background: {item.featureIconBg};"
                >
                  <FeatureIcon name={item.featureIcon} size={13.5} />
                </div>
              {:else if !item.fromHub}
                <div class="flex h-7 w-7 shrink-0 items-center justify-center rounded-md border border-border bg-panel">
                  {#if item.route}
                    <ModuleIcon route={item.route} size={14} class={active ? 'text-accent' : 'text-ink-subtle'} />
                  {:else if item.nativeTool}
                    <ExternalLink size={13.5} class={active ? 'text-accent' : 'text-ink-subtle'} />
                  {:else}
                    <Sparkles size={13.5} class={active ? 'text-accent' : 'text-ink-subtle'} />
                  {/if}
                </div>
              {/if}
              <div class="min-w-0 flex-1">
                <div class="truncate text-[13px] font-medium text-ink">{item.title}</div>
                {#if item.subtitle}<div class="truncate text-[11.5px] text-ink-subtle">{item.subtitle}</div>{/if}
              </div>
              {#if item.badge}
                <span class="shrink-0 rounded px-1.5 py-0.5 text-[10.5px] font-medium bg-surface text-ink-subtle ring-1 ring-border">
                  {item.badge}
                </span>
              {/if}
              <ChevronRight size={14} class="shrink-0 text-ink-subtle opacity-60" />
            </button>
          {/each}
        {/if}
      </div>

      <div class="flex items-center justify-between border-t border-border bg-panel-alt px-4 py-2 text-[11px] text-ink-subtle">
        <div class="flex items-center gap-3">
          <span><kbd class="font-mono">↑↓</kbd> 选择</span>
          <span><kbd class="font-mono">Enter</kbd> 执行/跳转</span>
          <span><kbd class="font-mono">Esc</kbd> 关闭</span>
        </div>
        <span>共 {filtered.length} 项</span>
      </div>
    </div>
  </div>
{/if}
