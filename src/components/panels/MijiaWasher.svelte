<script lang="ts">
  import { tick } from 'svelte';
  import {
    ArrowRight, Check, ChevronDown, ChevronUp, CircleDot, Droplets, Feather, Power, RotateCcw,
    Shirt, Sparkles, Timer, WashingMachine, Waves, Wind,
  } from 'lucide-svelte';
  import {
    actionText, issueText, modeText, options, statusText, washerLabel, washerPlan, washerValue,
    type Appliance, type Change, type MijiaAction, type Translate, type WasherField, type WasherValues,
  } from '../../lib/mijia';

  interface Props {
    device: Appliance;
    t: Translate;
    blocked: boolean;
    onEdit: () => void;
    onChange: (command: Change) => Promise<void>;
  }
  let { device: d, t, blocked, onEdit, onChange }: Props = $props();
  const w = $derived(d.washer!);
  const live = $derived(w.settings);
  const off = $derived(d.status === 0);
  const active = $derived(d.online === true && !d.issue && d.status != null);
  const can = (op: MijiaAction) => d.ops.includes(op);
  const editable = $derived(active && (off || can('washSettings')));
  const tabs = [['洗涤方案', 'Wash'], ['更多设置', 'Options'], ['智能投放', 'Dosing'], ['设备状态', 'Status']] as const;
  const features: WasherField[] = ['steam', 'highWater', 'sleep', 'recommend', 'sound'];
  const icons = [Sparkles, Shirt, Timer, Waves, Droplets, Wind, Feather, CircleDot];
  let tab = $state(0);
  let expanded = $state(false);
  let draft = $state<WasherValues>({});
  let pending = $state<Change | null>(null);
  let acknowledged = $state(false);
  let sheet: HTMLDivElement;
  const plan = $derived(washerPlan(d, draft));
  const dirty = $derived(plan.fields.length > 0);
  const review = $derived(pending && active && pending.revision === d.revision && can(pending.op) ? pending : null);
  const selected = (key: WasherField) => draft[key] ?? live[key];
  const show = (key: WasherField, value = selected(key)) => washerValue(d, key, value, t);
  const isAvailable = (key: WasherField) => live[key] != null || (off && ['washMode', 'washTemp', 'rinses', 'spin'].includes(key));
  const program = $derived(Number(selected('washMode')));
  const programs = $derived.by(() => {
    if (expanded) return options.washMode;
    const common = options.washMode.slice(0, 8);
    if (options.washMode.includes(program) && !common.includes(program)) common[7] = program;
    return common;
  });
  const door = $derived(w.door === 0 ? t('机门打开', 'Door open') : w.door === 2 ? t('机门已关', 'Door closed')
    : w.door === 3 ? t('机门已锁', 'Door locked') : w.door != null && w.door >= 4 && w.door <= 7
      ? t('机门不可打开', 'Door locked') : t('机门状态未知', 'Door unknown'));
  const supply = (low: boolean | null) => low == null ? '—' : low ? t('不足', 'Low') : t('正常', 'OK');
  const flag = (value: boolean | null) => value == null ? '—' : value ? t('已开启', 'On') : t('已关闭', 'Off');
  const text = (op: MijiaAction) => op === 'washSettings' && plan.mode ? t('切换程序', 'Switch program') : actionText(d, op, t);
  const restriction = $derived.by(() => {
    if (d.fault) return t('设备报告故障，请在米家查看详情。', 'Check the fault in Xiaomi Home.');
    if (w.locked) return t('童锁已开启，请在机身上确认。', 'Child lock is active. Check the washer.');
    if (w.protected) return t('安全远程控制已限制操作，请到洗衣机旁确认。', 'Remote safety is active. Check the washer in person.');
    if (d.status === 3 || d.status === 4 || d.status === 2) return t('当前任务期间无法更改洗涤设置。', 'Settings are locked during a cycle.');
    if (off && can('powerOn')) return t('关机时可预选，开机后再确认应用。', 'Choose now. Review after powering on.');
    if (!can('washSettings')) return t('暂时只能查看，请检查共享权限和机身状态。', 'Read only. Check sharing permissions and washer status.');
    if (w.door === 0) return t('机门打开，关好后才能启动。', 'Close the door before starting.');
    if (d.status === 1 && !can('startWash')) return t('启动条件未确认，请检查机门和安全设置。', 'Check the door and safety settings before starting.');
    if (d.status === 5) return t('本次洗衣已完成。', 'The cycle has finished.');
    return '';
  });

  function select(key: WasherField, value: boolean | number) {
    if (blocked || !editable || !isAvailable(key)) return;
    onEdit();
    if (value === live[key]) delete draft[key];
    else draft[key] = value;
  }
  function minutes(key: 'washTime' | 'shakeTime', input: HTMLInputElement) {
    if (input.validity.valid && Number.isInteger(input.valueAsNumber)) select(key, input.valueAsNumber);
    input.value = String(selected(key) ?? '');
  }
  function reset() { onEdit(); draft = {}; }
  async function prepare(op: MijiaAction) {
    if (blocked || !can(op) || (op === 'startWash' && dirty) || (op === 'washSettings' && !plan.step.length)) return;
    onEdit();
    acknowledged = false;
    pending = { op, key: d.key, revision: d.revision, ...(op === 'washSettings' && { changes: { ...plan.changes } }) };
    await tick();
    const dialog = sheet?.closest('dialog');
    if (dialog) dialog.scrollTop = 0;
    sheet?.querySelector<HTMLButtonElement>('[data-cancel]')?.focus({ preventScroll: true });
  }
  async function submit() {
    if (!review || blocked || (review.op === 'startWash' && (!acknowledged || dirty))) return;
    const command = review;
    pending = null;
    await onChange(command);
    await tick();
    // Only remove picks actually reported by the washer. No automatic next step.
    if (command.changes) for (const key of Object.keys(command.changes) as WasherField[]) {
      if (draft[key] === live[key]) delete draft[key];
    }
  }
  $effect(() => {
    if (pending && !review) pending = null;
  });
</script>

{#snippet row(label: string, value: string, warning = false)}
  <div class="row"><span>{label}</span><b class:warning>{value}</b></div>
{/snippet}

{#snippet choices(key: WasherField, values: number[])}
  {@const available = isAvailable(key)}
  <div class="setting" class:changed={plan.fields.includes(key)}>
    <span>{washerLabel(key, t)}</span>
    {#if available && editable}
      <div class="choices" role="group" aria-label={washerLabel(key, t)}>
        {#each values as n}
          <button type="button" aria-pressed={n === selected(key)} disabled={blocked} onclick={() => select(key, n)}>{show(key, n)}</button>
        {/each}
      </div>
    {:else}<b>{available ? show(key, live[key]) : t('未提供', 'Unavailable')}</b>{/if}
  </div>
{/snippet}

{#snippet toggle(key: WasherField)}
  {#if isAvailable(key) && editable}
    <button type="button" class="toggle" role="switch" aria-checked={!!selected(key)} disabled={blocked}
      class:changed={plan.fields.includes(key)} onclick={() => select(key, !selected(key))}>
      <span>{washerLabel(key, t)}</span><i></i>
    </button>
  {:else}{@render row(washerLabel(key, t), isAvailable(key) ? show(key, live[key]) : t('未提供', 'Unavailable'))}{/if}
{/snippet}

{#snippet duration(key: 'washTime' | 'shakeTime', max: number)}
  {#if isAvailable(key) && editable}
    <label class="duration" class:changed={plan.fields.includes(key)}><span>{washerLabel(key, t)}</span>
      <input type="number" min="0" {max} step="1" disabled={blocked} value={selected(key)}
        onchange={e => minutes(key, e.currentTarget)} onkeydown={e => { if (e.key === 'Enter') e.currentTarget.blur(); }} />
      {t('分钟', 'min')}
    </label>
  {:else}{@render row(washerLabel(key, t), isAvailable(key) ? show(key, live[key]) : t('未提供', 'Unavailable'))}{/if}
{/snippet}

<div class="washer" bind:this={sheet} data-qs-busy={dirty || !!review ? true : undefined}>
  {#if review}
    <div class="review" data-mi-review>
      <h3>{text(review.op)}</h3>
      <p>{statusText(d, t)} · {modeText(d, t)} · {door}</p>
      {#if review.op === 'washSettings'}
        {#each plan.step as key}
          <div class="row"><span>{washerLabel(key, t)}</span><span>{show(key, live[key])}</span><ArrowRight size={14} /><b>{show(key, review.changes?.[key])}</b></div>
        {/each}
        <p>{plan.mode ? t('只切换程序。洗衣机会载入预设，其他改动可在刷新后确认。', 'Only the program changes. Review any remaining picks after the washer loads its presets.')
          : t('只应用上面的设置，洗衣机不会自动开始洗涤。', 'Apply the listed settings only. The cycle will not start.')}</p>
      {:else if review.op === 'startWash'}
        {#each ['washTemp', 'rinses', 'spin', 'soakTime', 'washTime', 'steam', 'highWater', 'detergentAuto', 'softenerAuto'] as key}
          {@const field = key as WasherField}
          {#if live[field] != null}{@render row(washerLabel(field, t), show(field, live[field]))}{/if}
        {/each}
        <label class="ack"><input type="checkbox" bind:checked={acknowledged} />
          {d.mode === 13 ? t('我已确认滚筒内没有衣物、儿童或宠物，可以进行筒清洁。', 'I checked that the drum is empty and safe for cleaning.')
            : t('我已确认衣物适合当前程序和温度，机门关好，筒内没有儿童或宠物。', 'I checked the program and fabric temperature, the door is closed, and no children or pets are inside.')}
        </label>
      {:else if review.op === 'powerOn'}
        <p>{t('本次只开机。预选项会保留，等你确认后再发送。', 'This only powers on the washer. Your picks stay here for review.')}</p>
      {:else if review.op === 'stopWash'}
        <p>{t('结束后可能无法从当前进度继续。', 'You may lose the current progress.')}</p>
      {:else if review.op === 'pause'}
        <p>{t('暂停当前洗涤任务？', 'Pause this cycle?')}</p>
      {:else}<p>{t('确认关闭洗衣机电源？', 'Power off this washer?')}</p>{/if}
      <div class="actions">
        <button type="button" data-cancel onclick={() => pending = null}>{t('取消', 'Cancel')}</button>
        <button type="button" class="primary" disabled={blocked || (review.op === 'startWash' && !acknowledged)} onclick={submit}><Check size={15} />{t('确认执行', 'Confirm')}</button>
      </div>
    </div>
  {:else if !active}
    <p class="warning">{d.online === false ? t('设备离线，请检查电源和网络。', 'Offline. Check power and network.')
      : d.issue ? issueText(d.issue, t) : t('未读到设备状态，请刷新并检查共享权限。', 'Status unavailable. Refresh and check sharing permissions.')}</p>
  {:else}
    <div class="hero">
      <WashingMachine size={30} strokeWidth={1.6} />
      <div class="state">
        <strong>{statusText(d, t)}</strong>
        {#if w.minutes != null && (d.status === 2 || d.status === 3)}<b>{t(`剩余 ${w.minutes} 分钟`, `${w.minutes} min left`)}</b>
        {:else if d.status === 4 && w.reservationTime != null}<b>{t(`预约剩余 ${w.reservationTime} 分钟`, `Scheduled · ${w.reservationTime} min left`)}</b>{/if}
        <span>{t('当前', 'Current')} · {modeText(d, t)}　{door}</span>
      </div>
      {#each ['powerOn', 'powerOff'] as action}
        {@const op = action as MijiaAction}
        {#if can(op)}<button type="button" class:primary={off} disabled={blocked} onclick={() => prepare(op)}><Power size={15} />{text(op)}</button>{/if}
      {/each}
    </div>
    <nav aria-label={t('洗衣机设置', 'Washer settings')}>
      {#each tabs as label, i}<button type="button" aria-pressed={tab === i} onclick={() => tab = i}>{t(label[0], label[1])}</button>{/each}
    </nav>
    {#if tab === 0}
      <div class="title"><h3>{t('洗涤程序', 'Program')}</h3>
        {#if editable && isAvailable('washMode')}
          <button type="button" class="link" aria-expanded={expanded} onclick={() => expanded = !expanded}>
            {#if expanded}{t('收起', 'Show fewer')}<ChevronUp size={14} />{:else}{t(`全部 ${options.washMode.length} 种`, `All ${options.washMode.length}`)}<ChevronDown size={14} />{/if}
          </button>
        {:else}<b>{modeText(d, t)}</b>{/if}
      </div>
      {#if editable && isAvailable('washMode')}
        <div class="programs" role="group" aria-label={t('洗涤程序', 'Program')}>
          {#each programs as m (m)}
            {@const Icon = icons[options.washMode.indexOf(m)]}
            <button type="button" aria-pressed={program === m} disabled={blocked} onclick={() => select('washMode', m)}>
              {#if Icon}<Icon size={16} />{/if}{modeText(d, t, m)}{#if program === m}<Check size={13} strokeWidth={2.6} />{/if}
            </button>
          {/each}
        </div>
      {/if}
      {#if plan.mode}<p class="tip">{t('切换后会先读取新程序的默认值。你选的参数会保留，等待再次确认。', 'The new program will load its defaults. Your edits stay here for a separate review.')}</p>{/if}
      {@render choices('washTemp', options.washTemp)}
      {@render choices('rinses', options.rinses)}
      {@render choices('spin', options.spin)}
    {:else if tab === 1}
      {@render choices('soakTime', [0, 10, 20, 30])}
      <div class="pairs">
        {@render duration('washTime', 120)}{@render duration('shakeTime', 720)}
        {#each features as field}{@render toggle(field)}{/each}
      </div>
      <p class="tip">{t('洗涤时长可选 0–120 分钟，抖散可选 0–720 分钟。可用组合以洗衣机实际支持为准。', 'Wash time 0–120 min, tumble time 0–720 min. The washer may restrict some combinations.')}</p>
    {:else if tab === 2}
      <div class="pairs">
        {@render row(t('洗衣液余量', 'Detergent'), supply(w.detergentLow), !!w.detergentLow)}
        {#if w.disinfectant}{@render row(t('第二投放槽', 'Compartment 2'), t('消毒剂模式', 'Disinfectant'))}
        {:else}{@render row(t('柔顺剂余量', 'Softener'), supply(w.softenerLow), !!w.softenerLow)}{/if}
      </div>
      {@render toggle('detergentAuto')}
      {@render choices('detergentDose', [0, 1, 2, 3])}
      {#if !w.disinfectant}
        {@render toggle('softenerAuto')}
        {@render choices('softenerDose', [0, 1, 2, 3])}
      {/if}
      {@render toggle('beads')}
      <p class="tip">{t('投放量在自动投放开启时生效。使用凝珠时，请核对自动投放，避免重复添加。', 'Dose levels apply when auto-dosing is on. Check dosing when using pods to avoid adding detergent twice.')}</p>
    {:else}
      {@render row(t('机门', 'Door'), door, w.door === 0)}
      {@render row(t('童锁', 'Child lock'), flag(w.locked))}
      {@render row(t('安全远程控制', 'Remote safety'), flag(w.remoteProtection))}
      {@render row(t('远程操作保护', 'Safety restriction'), w.protected == null ? '—' : w.protected ? t('已触发', 'Active') : t('未触发', 'Inactive'), !!w.protected)}
      {#if w.cycles != null}{@render row(t('累计洗涤', 'Wash cycles'), t(`${w.cycles} 次`, `${w.cycles}`))}{/if}
      {#if w.filterDirty != null}{@render row(t('滤网', 'Filter'), w.filterDirty ? t('需要清洁', 'Clean filter') : t('正常', 'OK'), w.filterDirty)}{/if}
      {#if w.shakeReminder != null}{@render row(t('清新抖散提醒', 'Tumble reminder'), flag(w.shakeReminder))}{/if}
      {#if w.reservation === 2 || w.reservation === 3}
        {@render row(w.reservation === 2 ? t('距离预约开始', 'Until scheduled start') : t('距离预约结束', 'Until scheduled finish'), w.reservationTime == null ? '—' : t(`${w.reservationTime} 分钟`, `${w.reservationTime} min`))}
      {/if}
    {/if}
    <div class="bar">
      {#if restriction}<p class:warning={!!d.fault || !!w.protected || !!w.locked}>{restriction}</p>{/if}
      {#if plan.missing.length && !off}<p class="warning">{t('当前设备未提供', 'Unavailable')} · {plan.missing.map(k => washerLabel(k, t)).join('、')}</p>{/if}
      {#if dirty || can('pause') || can('stopWash') || can('startWash')}
        <div class="actions">
          {#if dirty}
            <span class="pending" role="status">{t(`${plan.fields.length} 项待应用`, `${plan.fields.length} pending`)}</span>
            <button type="button" class="link" disabled={blocked} onclick={reset}><RotateCcw size={13} />{t('重置', 'Reset')}</button>
            {#if plan.step.length}<button type="button" class="primary" disabled={blocked} onclick={() => prepare('washSettings')}>{text('washSettings')}<ArrowRight size={14} /></button>{/if}
          {/if}
          {#each ['stopWash', 'pause', 'startWash'] as action}
            {@const op = action as MijiaAction}
            {#if can(op) && !(op === 'startWash' && dirty)}
              <button type="button" class:primary={op !== 'stopWash'} disabled={blocked} onclick={() => prepare(op)}>{text(op)}</button>
            {/if}
          {/each}
        </div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .washer { --tint: color-mix(in srgb, var(--mi-accent) 76%, var(--text-ink)); --mist: color-mix(in srgb, var(--mi-accent) 12%, var(--bg-solid)); container-type: inline-size; font-size: 13px; }
  .hero, .state, .title, button, .row, .setting, .actions, .duration, .ack { display: flex; align-items: center; gap: 8px; }
  .hero { padding: 13px 16px; border-radius: 14px; gap: 14px; background: linear-gradient(105deg, var(--mist), color-mix(in srgb, var(--mi-accent) 6%, var(--bg-solid))); }
  .hero > :global(svg), .link, .pending, .changed > span { color: var(--tint); }
  .state { flex: 1; flex-wrap: wrap; gap: 3px 10px; }
  .state strong { font-size: 20px; font-weight: 650; }
  .state span { width: 100%; font-size: 12px; }
  .state span, p, .row, .setting, .duration { color: var(--text-muted); }
  b { color: var(--text-ink); font-weight: 570; }
  button { background: var(--bg-panel); border-radius: 9px; border: 1px solid var(--line-border); padding: 8px 12px; font-weight: 540; gap: 6px; cursor: pointer; justify-content: center; }
  button:disabled { opacity: .6; cursor: default; }
  button:enabled:hover { border-color: var(--tint); }
  button.primary { color: white; background: #087e75; border-color: transparent; }
  button.primary:enabled:hover { background: #096f67; }
  nav { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); border-bottom: 1px solid var(--line-border); margin: 7px 0 8px; }
  nav button, .link, .toggle { background: none; border: 0; border-radius: 0; padding: 11px 2px; }
  nav button { color: var(--text-muted); border-bottom: 2px solid transparent; }
  nav button[aria-pressed=true] { color: var(--tint); border-color: currentColor; font-weight: 650; }
  .title, .row, .toggle, .setting { justify-content: space-between; }
  .title { margin: 9px 0 7px; }
  h3 { font-size: 14px; font-weight: 630; }
  .link { padding: 5px 1px; }
  .link:enabled:hover { text-decoration: underline; }
  .choices, .programs, .pairs { display: grid; gap: 7px; grid-template-columns: repeat(4, minmax(0, 1fr)); }
  .programs { margin-bottom: 9px; }
  .programs button { padding: 9px 2px; background: var(--bg-sub-tile); font-size: 13px; min-height: 38px; }
  .programs :global(svg) { color: var(--tint); flex-shrink: 0; }
  .setting, .row, .duration, .toggle { min-height: 44px; padding: 6px 0; }
  .row, .toggle, .duration { border-bottom: 1px solid var(--line-border); }
  .setting > span { width: 96px; flex-shrink: 0; }
  .choices { flex: 1; grid-auto-flow: column; grid-auto-columns: 1fr; grid-template-columns: none; gap: 5px; }
  .choices button { padding: 6px 1px; min-height: 32px; font-size: 12px; font-variant-numeric: tabular-nums; }
  .choices button[aria-pressed=true], .programs button[aria-pressed=true] { background: var(--mist); border-color: var(--mi-accent); color: var(--tint); font-weight: 680; }
  .pairs { grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 0 24px; }
  .toggle { width: 100%; }
  .toggle i { width: 32px; border-radius: 20px; padding: 3px; background: var(--text-subtle); }
  .toggle i::after { display: block; content: ''; width: 13px; height: 13px; border-radius: 50%; background: white; }
  .toggle[aria-checked=true] i { background: var(--mi-accent); }
  .toggle[aria-checked=true] i::after { margin-left: auto; }
  .duration input { width: 72px; padding: 5px 6px; text-align: center; color: var(--text-ink); background: var(--bg-panel); border: 1px solid var(--line-border-strong); border-radius: 7px; }
  .duration span, .row > span:first-child { margin-right: auto; }
  .actions { justify-content: flex-end; flex-wrap: wrap; gap: 10px; }
  .pending { margin-right: auto; font-weight: 600; }
  .bar { margin-top: 8px; border-top: 1px solid var(--line-border); padding-top: 10px; }
  .bar:not(:has(p, .actions)) { display: none; }
  .bar p, .tip { font-size: 12px; line-height: 1.65; margin: 2px 0 6px; }
  .tip { margin: 9px 0; }
  .review h3 { font-size: 18px; }
  .review p { margin: 9px 0; line-height: 1.65; }
  .review .row { min-height: 33px; }
  .review .actions { margin-top: 16px; }
  .ack { padding: 12px; border-radius: 10px; background: var(--mist); cursor: pointer; align-items: start; }
  .ack input { margin-top: 3px; accent-color: var(--mi-accent); }
  .warning { color: var(--status-warn); }
  @container (max-width: 540px) {
    .setting { flex-wrap: wrap; gap: 5px; }
    .setting:has(.choices) > span { width: 100%; }
    .choices { grid-template-columns: repeat(4, minmax(0, 1fr)); grid-auto-flow: row; }
    .choices:has(:nth-child(6)) { grid-template-columns: repeat(3, 1fr); }
    .programs { grid-template-columns: repeat(3, minmax(0, 1fr)); }
    .pairs { grid-template-columns: 1fr; }
    .hero { padding: 10px; gap: 9px; }
  }
  @container (max-width: 365px) {
    .programs { grid-template-columns: repeat(2, minmax(0, 1fr)); }
    .hero > :global(svg) { display: none; }
    nav button { font-size: 12px; }
  }
  @media (max-height: 670px) {
    .hero { padding-block: 8px; }
    .setting, .row, .duration, .toggle { min-height: 37px; padding-block: 3px; }
    nav { margin-top: 3px; }
    .programs button { padding-block: 6px; min-height: 32px; }
  }
</style>
