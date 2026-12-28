<script lang="ts">
  import { onMount, type Component } from 'svelte';
  import { ArrowUpRight, Loader2, TriangleAlert, X } from 'lucide-svelte';
  import CategoryHubView from './components/CategoryHubView.svelte';
  import CommandPalette from './components/CommandPalette.svelte';
  import DetailBreadcrumb from './components/DetailBreadcrumb.svelte';
  import Sidebar from './components/Sidebar.svelte';
  import SeasonalTheme from './components/SeasonalTheme.svelte';
  import SkeletonPanel from './components/SkeletonPanel.svelte';
  import ToastHost from './components/ToastHost.svelte';
  import Topbar from './components/Topbar.svelte';
  import QuietUpdates from './components/QuietUpdates.svelte';
  import UpdateBanner from './components/UpdateBanner.svelte';
  import { getCachedView, loadView } from './lib/routes';
  import { appStore } from './lib/stores/app.svelte';
  import { taskStore } from './lib/stores/tasks.svelte';
  import type { RouteId } from './lib/types';

  let activeComponent = $state<Component | null>(getCachedView(appStore.activeRoute));
  let renderedRoute = $state<RouteId>(appStore.activeRoute);
  let loadError = $state<string | null>(null);
  let mainEl = $state<HTMLElement | null>(null);
  let scrolled = $state(false);
  let loadSeq = 0;

  $effect(() => {
    const route = appStore.activeRoute;
    const cached = getCachedView(route);
    loadError = null;
    if (cached) {
      activeComponent = cached;
      renderedRoute = route;
      if (mainEl) mainEl.scrollTop = 0;
      return;
    }
    const seq = ++loadSeq;
    activeComponent = null;
    void loadView(route)
      .then((comp) => {
        if (seq !== loadSeq) return;
        activeComponent = comp;
        renderedRoute = route;
        if (mainEl) mainEl.scrollTop = 0;
      })
      .catch((err) => {
        if (seq !== loadSeq) return;
        loadError = err instanceof Error ? err.message : String(err);
      });
  });

  $effect(() => {
    void appStore.activeHub;
    if (mainEl) mainEl.scrollTop = 0;
  });

  onMount(() => {
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const onSystemTheme = () => {
      if (appStore.settings.theme === 'system') {
        appStore.applyTheme(
          'system',
          appStore.settings.glassTint,
          appStore.settings.windowBackdrop,
        );
      }
    };
    mq.addEventListener('change', onSystemTheme);

    const onKeydown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        appStore.paletteOpen = !appStore.paletteOpen;
      } else if (e.altKey && e.key === 'ArrowLeft' && !appStore.paletteOpen) {
        if (appStore.returnToParentHub()) {
          e.preventDefault();
        }
      }
    };
    const onMouseUp = (e: MouseEvent) => {
      // Mouse side Back button (XButton1) returns from detail view to its parent Hub
      if (e.button === 3 && !appStore.paletteOpen) {
        if (appStore.returnToParentHub()) {
          e.preventDefault();
        }
      }
    };
    window.addEventListener('keydown', onKeydown);
    window.addEventListener('mouseup', onMouseUp);

    return () => {
      mq.removeEventListener('change', onSystemTheme);
      window.removeEventListener('keydown', onKeydown);
      window.removeEventListener('mouseup', onMouseUp);
      taskStore.destroy();
      appStore.destroy();
    };
  });
</script>

<SeasonalTheme />
<div class="wd-shell flex h-screen w-screen flex-col overflow-hidden text-ink">
  <div class="flex min-h-0 flex-1 overflow-hidden">
    <Sidebar />

    <div class:has-scroll={scrolled} class="wd-main-glass flex min-w-0 flex-1 flex-col overflow-hidden">
      <Topbar />

      {#if appStore.quiet?.available && appStore.settings.autoCheckUpdates && appStore.quiet.choice === null && appStore.activeRoute !== 'settings'}
        <QuietUpdates prompt />
      {:else if !appStore.quiet?.available || (!appStore.quiet.managed && appStore.quiet.choice !== null)}
        <UpdateBanner />
      {/if}

      {#if !appStore.inTauri}
        <div class="flex items-center gap-2 border-b border-warn/25 bg-warn/10 px-5 py-1.5 text-[11.5px] text-warn">
          <TriangleAlert size={13.5} class="shrink-0" />
          <span>当前处于浏览器预览模式（未连接 Tauri Rust 后端），请通过 <code class="font-mono">pnpm tauri dev</code> 或打包后的桌面端运行系统控制功能。</span>
        </div>
      {/if}

      {#if appStore.busyLabel || taskStore.activeBadges.length > 0}
        <div class="relative overflow-hidden border-b border-accent/25 bg-accent-soft px-5 py-1.5 text-[12px] text-accent">
          <div class="flex flex-wrap items-center gap-2">
            {#if appStore.busyLabel}
              <div class="flex items-center gap-1.5">
                <Loader2 size={13} class="animate-spin shrink-0" />
                <span class="font-medium">{appStore.busyLabel}</span>
              </div>
            {/if}
            {#each taskStore.activeBadges as badge (badge.id)}
              <div class="inline-flex items-center overflow-hidden rounded-full border border-accent/30 bg-panel/80 text-[11.5px] text-ink shadow-xs">
                <button
                  type="button"
                  onclick={() => appStore.navigate(badge.route, badge.tab, badge.navLabel)}
                  title="后台持续运行中，点击直达查看"
                  class="inline-flex items-center gap-1.5 px-2.5 py-0.5 hover:bg-accent/10 cursor-pointer transition-colors"
                >
                  <Loader2 size={11.5} class="animate-spin text-accent shrink-0" />
                  <span class="font-medium text-ink">{badge.label}</span>
                  {#if badge.detail}
                    <span class="max-w-[140px] truncate font-mono text-[10.5px] text-accent">
                      {badge.detail}
                    </span>
                  {/if}
                  <ArrowUpRight size={11} class="text-ink-subtle shrink-0" />
                </button>
                {#if badge.cancellable && badge.onCancel}
                  <button
                    type="button"
                    onclick={badge.onCancel}
                    title="取消此后台任务"
                    class="inline-flex h-full items-center border-l border-accent/20 px-1.5 py-0.5 text-ink-subtle hover:bg-danger/15 hover:text-danger cursor-pointer transition-colors"
                  >
                    <X size={11} />
                  </button>
                {/if}
              </div>
            {/each}
            {#if !appStore.busyLabel && taskStore.activeBadges.length > 0}
              <span class="ml-auto hidden text-[10.5px] text-ink-subtle sm:inline">
                切换页面不中断 · 点击胶囊可随时返回查看
              </span>
            {/if}
          </div>
          <div class="pointer-events-none absolute inset-x-0 bottom-0 h-[2px] overflow-hidden bg-accent/15">
            <div class="busy-bar h-full w-1/3 rounded-full bg-accent"></div>
          </div>
        </div>
      {/if}

      <main
        data-ready={!!activeComponent && !loadError}
        bind:this={mainEl}
        onscroll={(event) => (scrolled = event.currentTarget.scrollTop > 2)}
        class="app-canvas flex-1 overflow-y-auto"
      >
        {#if appStore.activeHub}
          {#key appStore.activeHub}
            <div class="view-enter">
              <CategoryHubView hubId={appStore.activeHub} />
            </div>
          {/key}
        {:else if loadError}
          <div data-qs-view-error class="mx-auto max-w-xl rounded-2xl border border-danger/40 bg-panel p-6 text-center space-y-2">
            <div class="text-[14px] font-semibold text-danger">模块加载失败</div>
            <div class="text-[12px] text-ink-subtle font-mono">{loadError}</div>
          </div>
        {:else if activeComponent}
          {@const ActiveView = activeComponent}
          {#key renderedRoute}
            <div class="view-enter">
              <DetailBreadcrumb />
              <ActiveView />
            </div>
          {/key}
        {:else}
          <SkeletonPanel />
        {/if}
      </main>
    </div>
  </div>
</div>

<CommandPalette />
<ToastHost />
