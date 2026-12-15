<script lang="ts">
  import { onMount } from 'svelte';
  import { ArrowUpRight, Check, ChevronRight, Copy, Keyboard, RefreshCw, RotateCcw, TriangleAlert } from 'lucide-svelte';
  import { api, formatApiError } from '../../lib/api';
  import { appStore } from '../../lib/stores/app.svelte';
  import type { InputMethodLiveState, InputMethodSnapshot } from '../../lib/types';

  type Setting = keyof InputMethodSnapshot['keyboard'] | 'perWindow' | 'legacyBar';
  const pinyin = '0804:{81D4E9C9-1D3B-41BC-9E6C-4B40BF79E35E}{FA550B04-5AD7-411F-A5AC-CA038EC515D7}';
  const keyLabels = [
    ['caps', 'Caps Lock'], ['leftShift', 'L Shift'], ['rightShift', 'R Shift'],
    ['ctrl', 'Ctrl'], ['alt', 'Alt'], ['num', 'Num Lock'],
  ] as const;

  let snapshot = $state<InputMethodSnapshot | null>(null);
  let live = $state<InputMethodLiveState | null>(null);
  let error = $state('');
  let reading = $state(false);
  let working = $state(false);
  let lastAudit = $state('');
  let draft = $state('');
  let languageKey = $state('');
  let layoutKey = $state('');
  let test = $state('');
  let composing = $state(false);
  let testBox: HTMLTextAreaElement;
  let alive = true;
  let sampling = false;
  let focusRefresh = false;
  let busy = $derived(reading || working || !appStore.inTauri);
  let methods = $derived(snapshot?.languages?.methods ?? []);
  let current = $derived(methods.find((m) => m.id === live?.activeTip));
  let staleDefault = $derived(Boolean(snapshot?.languages && snapshot.defaultTip &&
    !methods.some((m) => m.id === snapshot?.defaultTip)));
  let hasPinyin = $derived(methods.some((m) => m.id === pinyin));
  let service = $derived(snapshot?.service);
  const editableKeys = ['1', '2', '3'];
  let shortcutsReady = $derived(editableKeys.includes(languageKey) && editableKeys.includes(layoutKey));
  let shortcutConflict = $derived(shortcutsReady && languageKey !== '3' && languageKey === layoutKey);
  let shortcutsChanged = $derived(languageKey !== snapshot?.shortcuts?.language || layoutKey !== snapshot?.shortcuts?.layout);
  let outputType = $derived.by(() => {
    if (composing) return '正在选词';
    if (/[Ａ-Ｚａ-ｚ０-９]/.test(test)) return '含全角字母或数字';
    if (/[A-Z]/.test(test) && !/[a-z]/.test(test)) return '英文字母均为大写';
    if (/[a-z]/.test(test) && !/[A-Z]/.test(test)) return '英文字母均为小写';
    if (/[a-zA-Z]/.test(test)) return '大小写混合';
    if (/\p{Script=Han}/u.test(test)) return '已输入汉字';
    return '';
  });

  function methodLabel(method: (typeof methods)[number]): string {
    const english = appStore.settings.language === 'en-US';
    if (method.name === 'WeType') return english ? 'WeType' : '微信输入法';
    if (method.id === pinyin) return english ? 'Microsoft Pinyin' : '微软拼音';
    return method.name || method.language || method.id;
  }

  async function refresh(applied?: Setting | 'defaultTip' | 'shortcuts') {
    if (!appStore.inTauri || reading) return;
    reading = true;
    try {
      const result = await api.getInputMethodSnapshot();
      if (!alive) return;
      if (!applied || applied === 'defaultTip' || snapshot?.defaultTip !== result.defaultTip) {
        draft = result.defaultTip ?? '';
      }
      if (!applied || applied === 'shortcuts') {
        languageKey = result.shortcuts?.language ?? result.shortcuts?.legacy ?? '';
        layoutKey = result.shortcuts?.layout ?? '';
      }
      snapshot = result;
      error = '';
    } catch (err) {
      error = formatApiError(err);
    } finally {
      reading = false;
    }
  }

  async function sample() {
    if (sampling || !alive || document.hidden || !document.hasFocus() || !appStore.inTauri) return;
    sampling = true;
    try {
      const state = await api.inputMethodLiveState();
      if (alive && document.hasFocus()) live = state;
    } catch {
      live = null;
    } finally {
      sampling = false;
    }
  }

  onMount(() => {
    if (!appStore.inTauri) return;
    void refresh();
    void sample();
    const onFocus = () => {
      void sample();
      if (focusRefresh && !working) {
        focusRefresh = false;
        void refresh();
      }
    };
    const onBlur = () => { live = null; };
    const onKey = (e: KeyboardEvent) => {
      if (e.repeat || !['CapsLock', 'NumLock', 'Shift', 'Control', 'Alt', 'Meta', ' '].includes(e.key)) return;
      if (live) {
        live.caps = e.getModifierState('CapsLock');
        live.num = e.getModifierState('NumLock');
        if (e.code === 'ShiftLeft') live.leftShift = e.type === 'keydown';
        if (e.code === 'ShiftRight') live.rightShift = e.type === 'keydown';
        live.ctrl = e.ctrlKey;
        live.alt = e.altKey;
      }
      void sample();
    };
    window.addEventListener('focus', onFocus);
    window.addEventListener('blur', onBlur);
    window.addEventListener('keydown', onKey);
    window.addEventListener('keyup', onKey);
    const timer = setInterval(() => void sample(), 1000);
    return () => {
      alive = false;
      clearInterval(timer);
      window.removeEventListener('focus', onFocus);
      window.removeEventListener('blur', onBlur);
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('keyup', onKey);
    };
  });

  async function run(task: () => Promise<void>, reload = true) {
    if (busy) return;
    working = true;
    try {
      await task();
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    } finally {
      if (reload && alive) await refresh();
      working = false;
    }
  }

  function save(key: Setting | 'defaultTip' | 'shortcuts', value: boolean | string | NonNullable<InputMethodSnapshot['shortcuts']>) {
    void run(async () => {
      try {
        const result = await api.executeAction('tweaks.ime.set', { key, value });
        if (result.rollbackAvailable) lastAudit = result.auditId;
        appStore.pushToast('ok', result.message);
      } finally {
        if (alive) await refresh(key);
      }
    }, false);
  }

  function undo() {
    void run(async () => {
      const result = await api.rollbackAudit(lastAudit);
      lastAudit = '';
      appStore.pushToast('ok', result.message);
    });
  }

  function openSettings(tool: 'input_languages' | 'advanced_keyboard' | 'keyboard_accessibility' | 'pinyin_keys' | 'services') {
    focusRefresh = true;
    void appStore.openNativeTool(tool);
  }

  function trySwitch(action: 'capsOff' | 'toggleMode' | { id: string }) {
    void run(async () => {
      testBox.focus();
      if (typeof action === 'object') await api.switchInputMethod(action.id);
      else await api.inputMethodKey(action);
      await new Promise((resolve) => setTimeout(resolve, 200));
      if (!alive) return;
      await sample();
      if (action === 'capsOff' && live?.caps) {
        appStore.pushToast('warn', '大写锁定仍开启，请检查键盘或系统的解锁方式');
      } else if (typeof action === 'object' && live?.activeTip !== action.id) {
        appStore.pushToast('warn', '暂未确认输入法切换，请在试打区验证');
      } else if (action === 'toggleMode') {
        appStore.pushToast('info', '已轻按左 Shift，请在试打区确认中英文状态');
      }
    }, false);
  }

  function startService() {
    const name = service?.name;
    if (!name) return;
    void run(async () => {
      const result = await api.executeAction('service.control', { name, op: 'start' });
      await appStore.refreshElevation();
      appStore.pushToast('info', result.message);
    });
  }

  function convert(mode: 'upper' | 'lower' | 'narrow') {
    const from = testBox.selectionStart;
    const to = testBox.selectionEnd;
    const selected = from !== to;
    const text = selected ? test.slice(from, to) : test;
    let next: string;
    if (mode === 'narrow') {
      next = text.replace(/[Ａ-Ｚａ-ｚ０-９]/g, (char) => String.fromCharCode(char.charCodeAt(0) - 0xfee0));
    } else {
      next = text.replace(/[A-Za-zＡ-Ｚａ-ｚ]/g, (char) => mode === 'upper' ? char.toUpperCase() : char.toLowerCase());
    }
    test = selected ? test.slice(0, from) + next + test.slice(to) : next;
    testBox.focus();
    if (selected) testBox.setSelectionRange(from, to);
  }

  async function copyTest() {
    try {
      await navigator.clipboard.writeText(test);
      appStore.pushToast('ok', '已复制试打内容');
    } catch (err) {
      appStore.pushToast('warn', formatApiError(err));
    }
  }
</script>

{#snippet keyChoices(selected: string)}
  {#if !editableKeys.includes(selected)}
    <option value={selected} disabled>{selected === '4' ? '其他快捷键' : '系统默认'}</option>
  {/if}
  <option value="1">Alt + Shift</option>
  <option value="2">Ctrl + Shift</option>
  <option value="3">不分配</option>
{/snippet}

{#snippet option(key: Setting, title: string, hint: string, value: boolean | null)}
  <div class="flex items-center justify-between gap-4 py-3">
    <div>
      <div class="text-[13px] font-medium text-ink">{title}</div>
      <p class="mt-0.5 text-[12px] leading-relaxed text-ink-muted">{hint}</p>
    </div>
    {#if value === null}
      <span class="shrink-0 text-[12px] text-ink-subtle">状态未知</span>
    {:else}
      <button type="button" role="switch" aria-checked={value} aria-label={title} disabled={busy}
        onclick={() => save(key, !value)}
        class="wd-switch relative h-[22px] w-[40px] shrink-0 cursor-pointer rounded-full transition-colors disabled:opacity-50">
        <span class="absolute left-0.5 top-0.5 h-[18px] w-[18px] rounded-full bg-white shadow transition-transform {value ? 'translate-x-[18px]' : ''}"></span>
      </button>
    {/if}
  </div>
{/snippet}

<div class="space-y-4 pb-3 text-[12.5px] text-ink">
  <header class="flex flex-wrap items-center justify-between gap-3">
    <div class="flex items-center gap-2.5">
      <Keyboard size={19} class="text-accent" />
      <h2 class="text-[16px] font-semibold">输入法与键盘修复</h2>
    </div>
    <div class="flex flex-wrap items-center gap-2">
      {#if lastAudit}
        <button type="button" class="ime-btn" disabled={busy} onclick={undo}>
          <RotateCcw size={13} /><span>撤销上次调整</span>
        </button>
      {/if}
      <button type="button" class="ime-btn" disabled={busy} onclick={() => { void refresh(); void sample(); }}>
        <RefreshCw size={13} class={busy && appStore.inTauri ? 'animate-spin' : ''} />
        <span>{working ? '正在处理…' : reading ? '正在检测…' : '重新检测'}</span>
      </button>
    </div>
  </header>

  {#if !appStore.inTauri}
    <p class="text-ink-muted">请在 WinDeck 桌面端使用此功能。</p>
  {:else if error}
    <p role="alert" class="text-danger">{error}</p>
  {/if}

  <section class="wd-glass-card space-y-3.5 rounded-2xl p-5">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div class="flex flex-wrap items-center gap-2">
        <h3 class="text-[14px] font-semibold">按键状态与试打</h3>
        <span class="text-ink-subtle">当前窗口</span>
        <span class="font-medium text-accent" data-no-i18n>{current ? methodLabel(current) : live?.activeTip?.slice(0, 4) ?? '—'}</span>
      </div>
      <button type="button" class="ime-link" onclick={() => appStore.navigate('display', 'keyboard')}>
        <span>完整键盘测试</span><ArrowUpRight size={13} />
      </button>
    </div>
    <div class="flex flex-wrap items-center gap-2">
      {#each keyLabels as [key, label]}
        {@const pressed = live?.[key]}
        <div class="flex items-center gap-2 rounded-lg border px-2.5 py-2 font-mono text-[11.5px] shadow-sm
          {pressed ? key === 'caps' ? 'border-warn/50 bg-warn/10 text-warn' : 'border-accent/40 bg-accent-soft text-accent' : 'border-border bg-surface text-ink-muted'}">
          <span class="h-1.5 w-1.5 rounded-full {pressed ? 'bg-current' : 'bg-ink-subtle/35'}"></span>
          <span>{label}</span>
          {#if key === 'caps' || key === 'num'}<span class="text-[10px]">{live ? pressed ? 'ON' : 'OFF' : '—'}</span>{/if}
        </div>
      {/each}
    </div>
    {#if live?.caps}
      <div class="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-warn/25 bg-warn/10 px-3.5 py-2.5">
        <div class="flex items-center gap-2"><TriangleAlert size={15} class="text-warn" /><span>大写锁定已开启，英文字母可能一直大写。</span></div>
        <button type="button" class="ime-primary" disabled={busy || composing} onclick={() => trySwitch('capsOff')}>关闭大写锁定</button>
      </div>
    {:else if live?.leftShift || live?.rightShift || live?.ctrl || live?.alt}
      <p class="text-warn">有组合键处于按下状态。若已松手，请轻按对应按键并检查粘滞键。</p>
    {/if}
    <div class="overflow-hidden rounded-xl border border-border-strong bg-surface/60 focus-within:border-accent">
      <textarea bind:this={testBox} bind:value={test} rows="2" maxlength="12000" autocomplete="off" spellcheck="false"
        aria-label="试打区" placeholder="试着输入 abc、ABC 和中文，或粘贴需要修正的文字"
        oncompositionstart={() => (composing = true)} oncompositionend={() => (composing = false)}
        onblur={() => (composing = false)}
        class="block min-h-16 w-full resize-y bg-transparent px-3.5 py-3 text-[14px] leading-relaxed text-ink outline-none"></textarea>
      <div class="flex flex-wrap items-center gap-2 border-t border-border bg-panel-alt/70 px-3 py-2">
        <button type="button" class="ime-link" disabled={busy || composing || !live} onclick={() => trySwitch('toggleMode')}>
          <span>轻按 Shift 切中英文</span>
        </button>
        <div class="ml-auto flex flex-wrap items-center gap-x-3 gap-y-1">
          <button type="button" class="ime-link" disabled={!test || composing} onclick={() => convert('lower')}>转小写</button>
          <button type="button" class="ime-link" disabled={!test || composing} onclick={() => convert('upper')}>转大写</button>
          <button type="button" class="ime-link" disabled={!test || composing} onclick={() => convert('narrow')}>字母数字转半角</button>
          <button type="button" class="ime-link" disabled={!test || composing} onclick={() => void copyTest()}><Copy size={12} /><span>复制</span></button>
          <button type="button" class="ime-link" disabled={!test || composing} onclick={() => { test = ''; testBox.focus(); }}>清空</button>
        </div>
      </div>
    </div>
    <div class="flex flex-wrap items-center justify-between gap-2 text-[11.5px] text-ink-muted">
      <span>{outputType || '试打文字仅留在本页。选中文字可局部转换。'}</span>
      {#if snapshot?.weTypeSettings}
        <button type="button" class="ime-link" disabled={busy} onclick={() => void run(api.openWeTypeSettings, false)}>
          <span>微信输入法设置</span><ArrowUpRight size={13} />
        </button>
      {/if}
      {#if hasPinyin}
        <button type="button" class="ime-link" disabled={busy} onclick={() => openSettings('pinyin_keys')}>
          <span>微软拼音按键设置</span><ArrowUpRight size={13} />
        </button>
      {/if}
    </div>
  </section>

  {#if snapshot}
    <section class="wd-glass-card rounded-2xl px-5 py-4">
      <div class="mb-3 flex flex-wrap items-center justify-between gap-2">
        <h3 class="text-[14px] font-semibold">输入法切换</h3>
        <div class="flex flex-wrap items-center gap-4">
          <button type="button" class="ime-link" onclick={() => openSettings('input_languages')}><span>添加或管理输入法</span><ArrowUpRight size={13} /></button>
          <button type="button" class="ime-link" onclick={() => openSettings('advanced_keyboard')}><span>高级键盘设置</span><ArrowUpRight size={13} /></button>
        </div>
      </div>
      {#if !snapshot.languages}
        <p class="text-warn">未能读取用户语言列表，请重新检测或打开 Windows 高级键盘设置。</p>
      {:else}
        {#if staleDefault}
          <div class="mb-3 flex items-start gap-2 rounded-xl border border-warn/25 bg-warn/10 px-3 py-2.5">
            <TriangleAlert size={15} class="mt-0.5 shrink-0 text-warn" />
            <p class="leading-relaxed">默认输入法已不在启用列表中。可改为跟随语言列表，或选择下方可用输入法。</p>
          </div>
        {/if}
        <div class="flex flex-wrap items-center justify-between gap-3 py-1">
          <label for="ime-default" class="font-medium">默认输入法</label>
          <div class="flex min-w-0 flex-wrap items-center gap-2">
            {#if snapshot.defaultTip === null}
              <span class="text-warn">默认项读取失败</span>
            {:else}
              <select id="ime-default" disabled={busy} bind:value={draft}
                class="min-w-44 max-w-72 rounded-lg border border-border-strong bg-panel-alt px-2 py-1.5 text-ink">
                {#if staleDefault}
                  <option value={snapshot.defaultTip} disabled>原默认项不可用</option>
                {/if}
                <option value="">跟随语言列表</option>
                {#each methods as method (method.id)}
                  <option value={method.id} data-no-i18n>{methodLabel(method)} · {method.language}</option>
                {/each}
              </select>
              <button type="button" class="ime-primary" disabled={busy || draft === snapshot.defaultTip}
                onclick={() => save('defaultTip', draft)}>应用默认项</button>
            {/if}
          </div>
        </div>
        <div class="mt-3 divide-y divide-border rounded-xl border border-border bg-surface/60 px-3.5">
          {#each methods as method (method.id)}
            <div class="flex items-center justify-between gap-3 py-2.5">
              <div class="min-w-0">
                <div class="flex flex-wrap items-center gap-x-2">
                  <span class="font-medium" data-no-i18n>{methodLabel(method)}</span>
                  <span class="text-[11.5px] text-ink-muted" data-no-i18n>{method.language}</span>
                </div>
                {#if appStore.settings.uiMode === 'expert'}
                  <div class="mt-1 break-all font-mono text-[10.5px] text-ink-subtle">{method.id}</div>
                {/if}
              </div>
              {#if current?.id === method.id}
                <span class="inline-flex shrink-0 items-center gap-1 text-[12px] font-medium text-ok"><Check size={13} /><span>当前使用</span></span>
              {:else}
                <button type="button" class="ime-btn shrink-0" disabled={busy || composing || !live}
                  onclick={() => trySwitch(method)}>切换到此输入法</button>
              {/if}
            </div>
          {:else}
            <p class="py-3 text-ink-muted">当前语言列表没有可识别的输入法，请在 Windows 中添加键盘。</p>
          {/each}
        </div>
        <p class="mt-2.5 text-[11.5px] leading-relaxed text-ink-muted">
          {#if methods.length === 1}
            仅启用一种输入法。Win + 空格用于切换输入法，中英文切换键由输入法自身设置。
          {:else if methods.length > 1}
            点击切换会向当前桌面发送切换请求。也可按 Win + 空格选择输入法。
          {/if}
        </p>
        <div class="mt-1 divide-y divide-border">
          {@render option('perWindow', '为每个窗口记住输入法', '切换应用时想继续使用同一种输入法，可关闭此项。', snapshot.languages.perWindow)}
          {@render option('legacyBar', '使用桌面语言栏', '任务栏输入法图标消失时，可关闭旧版语言栏。', snapshot.languages.legacyBar)}
        </div>
      {/if}
      {#if snapshot.shortcuts}
        <details class="group border-t border-border pt-3">
          <summary class="flex cursor-pointer list-none items-center justify-between gap-2 font-medium">
            <span>切换快捷键</span>
            <ChevronRight size={14} class="text-ink-subtle transition-transform group-open:rotate-90" />
          </summary>
          <div class="mt-3 flex flex-wrap items-end gap-3">
            <label class="flex min-w-40 flex-1 flex-col gap-1.5">
              <span>切换输入语言</span>
              <select class="rounded-lg border border-border-strong bg-panel-alt px-2 py-1.5" bind:value={languageKey} disabled={busy}>
                {@render keyChoices(languageKey)}
              </select>
            </label>
            <label class="flex min-w-40 flex-1 flex-col gap-1.5">
              <span>切换键盘布局</span>
              <select class="rounded-lg border border-border-strong bg-panel-alt px-2 py-1.5" bind:value={layoutKey} disabled={busy}>
                {@render keyChoices(layoutKey)}
              </select>
            </label>
            <button type="button" class="ime-primary" disabled={busy || !shortcutsReady || !shortcutsChanged || shortcutConflict}
              onclick={() => save('shortcuts', { language: languageKey, layout: layoutKey, legacy: languageKey })}>
              应用快捷键
            </button>
          </div>
          <p class="mt-2 text-[11.5px] {shortcutConflict ? 'text-warn' : 'text-ink-muted'}">
            {shortcutConflict ? '语言和键盘布局需要使用不同的快捷键' : '请为两项分别选择组合键或“不分配”。Win + 空格仍可用于切换。'}
          </p>
        </details>
      {:else}
        <p class="text-ink-muted">请在高级键盘设置中查看自定义快捷键。</p>
      {/if}
    </section>

    <section class="wd-glass-card rounded-2xl px-5 py-4">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <h3 class="text-[14px] font-semibold">大小写与误触</h3>
        <button type="button" class="ime-link" onclick={() => openSettings('keyboard_accessibility')}><span>键盘辅助设置</span><ArrowUpRight size={13} /></button>
      </div>
      <div class="divide-y divide-border">
        {@render option('toggleTone', '锁定键提示音', '按下 Caps Lock、Num Lock 或 Scroll Lock 时播放提示音。', snapshot.keyboard.toggleTone)}
        {@render option('sticky', '粘滞键', '松开 Shift 后仍像按住一样时，检查此项。', snapshot.keyboard.sticky)}
        {@render option('stickyShortcut', '连按五次 Shift 启用粘滞键', '中英文切换时经常弹出粘滞键提示，可关闭该快捷方式。', snapshot.keyboard.stickyShortcut)}
        {@render option('filter', '筛选键', '快速输入时漏字、短按没有反应，可检查此项。', snapshot.keyboard.filter)}
        {@render option('filterShortcut', '长按右 Shift 八秒启用筛选键', '长按 Shift 容易误触时，可关闭该快捷方式。', snapshot.keyboard.filterShortcut)}
      </div>
    </section>

    <section class="wd-glass-card rounded-2xl px-5 py-4">
      <div class="flex flex-wrap items-center justify-between gap-2">
        <h3 class="text-[14px] font-semibold">切换失灵与输入服务</h3>
        <button type="button" class="ime-link" onclick={() => openSettings('services')}><span>Windows 服务</span><ArrowUpRight size={13} /></button>
      </div>
      <div class="mt-1 divide-y divide-border">
        <div class="flex items-center justify-between gap-3 py-3">
          <div>
            <div class="font-medium">文字输入服务</div>
            <div class="mt-1 font-mono text-[11px] text-ink-muted">{service?.name ?? '—'}</div>
          </div>
          {#if service?.disabled}
            <button class="ime-link" type="button" onclick={() => openSettings('services')}><span>已禁用，打开服务管理器</span><ChevronRight size={13} /></button>
          {:else if service?.state === 'Stopped'}
            <button type="button" class="ime-btn" disabled={busy} onclick={startService}>启动服务（管理员）</button>
          {:else}
            <span class={service?.state === 'Running' ? 'text-ok' : 'text-ink-muted'}>{service?.state === 'Running' ? '运行中' : service?.state ?? '状态未知'}</span>
          {/if}
        </div>
        <div class="flex items-center justify-between gap-3 py-3">
          <div><div class="font-medium">当前会话的输入进程</div><div class="mt-1 font-mono text-[11px] text-ink-muted">ctfmon.exe</div></div>
          {#if snapshot.ctfmon === false}
            <button type="button" class="ime-primary" disabled={busy || service?.disabled || service?.state === 'Stopped'}
              onclick={() => void run(api.startInputProcess)}>恢复输入进程</button>
          {:else}
            <span class={snapshot.ctfmon ? 'text-ok' : 'text-ink-muted'}>{snapshot.ctfmon ? '运行中' : '状态未知'}</span>
          {/if}
        </div>
      </div>
      {#if service?.disabled}
        <p class="text-[12px] leading-relaxed text-warn">在服务属性中把启动类型设为手动或自动，启动服务后重新登录 Windows。</p>
      {/if}
    </section>
  {/if}
</div>

<style lang="postcss">
  @reference "../../app.css";

  .ime-btn, .ime-primary, .ime-link {
    @apply inline-flex cursor-pointer items-center justify-center gap-1.5 text-[12px] font-medium transition-colors disabled:cursor-default disabled:opacity-50;
  }
  .ime-btn {
    @apply rounded-lg border border-border-strong bg-panel px-3 py-1.5 text-ink-muted enabled:hover:border-accent/50 enabled:hover:text-accent;
  }
  .ime-primary {
    @apply rounded-lg bg-accent px-3.5 py-1.5 text-accent-ink enabled:hover:brightness-110;
  }
  .ime-link {
    @apply text-accent enabled:hover:underline;
  }
</style>
