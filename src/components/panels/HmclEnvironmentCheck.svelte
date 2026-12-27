<script lang="ts">
  import { onMount } from 'svelte';
  import { CircleCheck, CircleHelp, ExternalLink, RefreshCw, TriangleAlert } from 'lucide-svelte';
  import { api } from '../../lib/api';
  import { formatBytes } from '../../lib/format';
  import { gameJavaPresent, launcherJava, vanillaJava, type HmclEnvironment } from '../../lib/hmcl-environment';
  import { appStore } from '../../lib/stores/app.svelte';

  const t = (zh: string, en: string) => appStore.settings.language === 'en-US' ? en : zh;
  let report = $state<HmclEnvironment>();
  let checking = $state(false);
  let linkError = $state(false);
  const result = $derived(report && launcherJava(report));

  async function inspect() {
    if (checking) return;
    checking = true;
    try {
      report = await api.inspectHmclEnvironment();
    } catch {
      report = undefined;
    } finally {
      checking = false;
    }
  }

  async function getJava() {
    linkError = false;
    try { await api.openHmclSite(true); } catch { linkError = true; }
  }

  onMount(() => { void inspect(); });
</script>

<section aria-label={t('运行环境', 'Runtime check')} aria-busy={checking}>
  <div class="flex items-center gap-2">
    <div class="flex min-w-0 flex-1 items-center gap-1.5 font-semibold" role="status">
      {#if checking}
        {t('正在检测本机环境…', 'Checking this PC…')}
      {:else if !result}
        <CircleHelp size={15} />{t('未能检测运行环境', 'Could not check this PC')}
      {:else if result.state === 'found'}
        <CircleCheck size={15} class="text-ok" />{t('已检测到', 'Found')} Java {result.selected.version} · {result.selected.arch}
      {:else}
        <TriangleAlert size={15} class="text-warn" />
        {#if result.state === 'old'}{t('Java 版本过低', 'Java is too old for HMCL')}
        {:else if result.state === 'override'}{t('请检查 HMCL_JAVA_HOME', 'Check HMCL_JAVA_HOME')}
        {:else if result.state === 'x86'}{t('检测到 32 位 Java', 'Found 32-bit Java')}
        {:else if result.state === 'unknown'}{t('无法确认 Java 版本', 'Java version unknown')}
        {:else if result.state === 'incompatible'}{t('未找到匹配的 javaw.exe', 'No compatible javaw.exe')}
        {:else}{t('未检测到 Java', 'Java not detected')}{/if}
      {/if}
    </div>
    <button class="refresh" type="button" onclick={inspect} disabled={checking}>
      <span class:animate-spin={checking}><RefreshCw size={13} /></span>{t('重新检测', 'Recheck')}
    </button>
  </div>
  {#if report && result}
    <p class="small mt-1.5">{report.windows} {report.arch}{#if report.memory}{' · '}{t('内存', 'RAM')} {formatBytes(report.memory)}{/if}{#if report.downloadFree !== null}{' · '}{t('下载盘可用', 'Free on download drive')} {formatBytes(report.downloadFree)}{/if}</p>
    {#if report.exclamationInPath}
      <p class="mt-1.5 text-warn">{t('下载路径含英文感叹号。请将 HMCL 移到路径不含 ! 的目录后再启动。', 'Move HMCL to a path without an exclamation mark (!) before launching.')}</p>
    {/if}
    {#if report.downloadFree !== null && report.downloadFree < 48 * 1024 ** 2}
      <p class="mt-1.5 text-warn">{t('下载盘空间较少，可能无法保存启动器。', 'There may be too little free space to save the launcher.')}</p>
    {/if}
    {#if result.state !== 'found'}
      <p class="mt-2">
        {#if result.state === 'override'}
          {t('启动器优先使用这个变量。请确认它指向含 bin\\javaw.exe 的 Java 17+ 目录，修改后重开 WinDeck。', 'This setting takes priority. Point it to a Java 17+ folder with bin\\javaw.exe, then restart WinDeck.')}
        {:else if result.state === 'x86'}
          {t('新版游戏需要 64 位 Java。建议使用与系统架构匹配的版本。', 'Recent games need 64-bit Java. Choose a build for your Windows architecture.')}
        {:else}
          {t('HMCL 需要 Java 17 或更高版本。可以先下载启动器，再安装 64 位 Java。', 'HMCL needs Java 17 or newer. You can download it now and install 64-bit Java later.')}
        {/if}
      </p>
      {@render javaLink()}
    {/if}
    <details class="mt-2">
      <summary>{t('Java 路径与游戏版本', 'Java paths and game versions')}</summary>
      {#each report.runtimes as runtime}
        <div class="mt-2">
          <div class="font-medium">Java {runtime.version ?? '?'} · {runtime.arch}{runtime.pinned ? ' · HMCL_JAVA_HOME' : ''}</div>
          <code class="small block select-text break-all" dir="ltr">{runtime.path}</code>
        </div>
      {/each}
      <p class="small mt-2">{t('仅检查本机常见目录和注册信息，不运行 Java。启动器需要 Java 17+，下表是原版游戏各自使用的版本。', 'Local metadata only. WinDeck does not run Java. HMCL needs Java 17+. Vanilla game runtimes are listed separately.')}</p>
      <table>
        <thead><tr><th>Minecraft</th><th>Java</th><th>{t('本机', 'This PC')}</th></tr></thead>
        <tbody>
          {#each vanillaJava as [range, major]}
            {@const found = gameJavaPresent(report, major)}
            <tr><td>{range}</td><td>{major}</td><td class:text-ok={found}>{found ? t('已找到', 'Found') : t('未检测到', 'Not found')}</td></tr>
          {/each}
        </tbody>
      </table>
      <p class="small">{t('无需全部安装。HMCL 可按游戏版本选择或提示下载 Java，整合包请参照作者要求。', 'You only need the version you play. HMCL can select a runtime or offer to download it. Check modpack requirements separately.')}</p>
      {#if result.state === 'found'}{@render javaLink()}{/if}
    </details>
  {:else if !checking}
    <p class="mt-1.5">{t('可继续下载。启动 HMCL 需要 Java 17 或更高版本。', 'Download is still available. HMCL requires Java 17 or newer.')}</p>
    {@render javaLink()}
  {/if}
  {#if linkError}<p class="mt-1.5 text-danger" role="alert">{t('无法打开浏览器，请访问 adoptium.net。', 'Cannot open the browser. Visit adoptium.net.')}</p>{/if}
</section>

{#snippet javaLink()}
  <button type="button" class="java-page" onclick={getJava}>{t('打开 Java 下载页', 'Get Java')} · Adoptium <ExternalLink size={12} /></button>
{/snippet}

<style>
  section { background: var(--bg-sub-tile); border: 1px solid var(--line-border); border-radius: 12px; padding: 12px 14px; margin-top: 14px; line-height: 1.55; }
  .small, .refresh, table { color: var(--text-muted); font-size: 12px; }
  button { display: inline-flex; align-items: center; gap: 5px; cursor: pointer; }
  button:hover, summary:hover { color: var(--accent-main); }
  .java-page { color: var(--accent-main); margin-top: 6px; font-weight: 550; }
  .refresh:disabled { opacity: .55; cursor: default; }
  summary { font-size: 12px; font-weight: 550; cursor: pointer; }
  table { width: 100%; margin: 8px 0; font-variant-numeric: tabular-nums; }
  th, td { text-align: left; border-bottom: 1px solid var(--line-border); padding: 3px 0; }
  th:last-child, td:last-child { text-align: right; }
</style>
