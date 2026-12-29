<script lang="ts">
  import { Check, ShieldAlert, TriangleAlert } from 'lucide-svelte';
  import {
    actionText, applianceName, choiceText, issueText, metric, modeText, options, statusText,
    type Appliance, type Change, type MijiaAction, type Translate,
  } from '../../lib/mijia';

  interface Props {
    device: Appliance;
    t: Translate;
    blocked: boolean;
    onChange: (request: Change) => Promise<void>;
  }
  let { device: d, t, blocked, onChange }: Props = $props();
  let pending = $state<Change | null>(null);
  let acknowledged = $state(false);
  const kettle = $derived(d.kettle);
  const reading = $derived(metric(d, t));
  const active = $derived(d.online === true && d.status !== null && !d.issue);
  const can = (op: MijiaAction) => d.ops.includes(op);
  const toggles: MijiaAction[] = ['warmOn', 'warmOff', 'coolOn', 'coolOff', 'chlorineOn', 'chlorineOff'];
  const commands: MijiaAction[] = ['stopHeat', 'startHeat'];
  const isStart = $derived(pending?.op === 'startHeat');
  const current = $derived.by(() => {
    if (!pending || pending.value == null) return '';
    return pending.op === 'waterMode' ? choiceText(d, pending.op, pending.value, t) : `${pending.value} °C`;
  });

  function review(op: MijiaAction, value?: number) {
    if (blocked || !can(op)) return;
    acknowledged = false;
    pending = { op, key: d.key, revision: d.revision, value };
  }
  async function submit() {
    if (!pending || blocked || (isStart && !acknowledged)) return;
    const command = pending;
    pending = null;
    await onChange(command);
  }
  const enabled = (b: boolean | null) => b == null ? '—' : b ? t('开启', 'On') : t('关闭', 'Off');
</script>

{#snippet detail(label: string, value: string, warning = false)}
  <div class="line"><span>{label}</span><b class:warning>{value}</b></div>
{/snippet}

{#snippet selection(op: 'waterMode', value: number | null)}
  {#if can(op)}
    <label class="line"><span>{actionText(d, op, t)}</span>
      <select disabled={blocked} value={value} onchange={e => {
        const next = Number(e.currentTarget.value);
        e.currentTarget.value = String(value);
        if (next !== value) review(op, next);
      }}>
        {#if value == null || !options[op].includes(value)}
          <option disabled {value}>{value == null ? '—' : choiceText(d, op, value, t)}</option>
        {/if}
        {#each options[op] as n}<option value={n}>{choiceText(d, op, n, t)}</option>{/each}
      </select>
    </label>
  {:else}
    {@render detail(actionText(d, op, t), value == null ? '—' : choiceText(d, op, value, t))}
  {/if}
{/snippet}

{#snippet degrees(op: 'warmTemp' | 'targetTemp', value: number | null, max: number)}
  {#if can(op) && value != null}
    <label class="line"><span>{actionText(d, op, t)}</span>
      <select disabled={blocked} value={value} onchange={e => {
        const next = Number(e.currentTarget.value);
        e.currentTarget.value = String(value);
        if (next !== value) review(op, next);
      }}>
        {#if value < 40 || value > max || !Number.isInteger(value)}<option disabled {value}>{value} °C</option>{/if}
        {#each Array.from({length: max - 39}, (_, i) => i + 40) as n}<option value={n}>{n} °C</option>{/each}
      </select>
    </label>
  {:else}
    {@render detail(actionText(d, op, t), value == null ? '—' : `${value} °C`)}
  {/if}
{/snippet}

{#if pending}
  <div class="review" data-mi-review>
    <ShieldAlert size={24} class="text-warn" />
    <h3>{actionText(d, pending.op, t)}{current ? ` · ${current}` : ''}</h3>
    <p>{applianceName(d, t)} · {modeText(d, t)} · {statusText(d, t)}</p>
    {#if pending.op === 'startHeat' && kettle}
      {#if kettle.outlet != null}
        {@render detail(t('出水温度设定', 'Outlet temperature'), `${kettle.outlet} °C`)}
        {@render detail(t('煮沸', 'Boil'), enabled(kettle.boil))}
      {:else if kettle.target != null}
        {@render detail(t('目标温度', 'Target temperature'), `${kettle.target} °C`)}
      {/if}
      {#if kettle.warm && kettle.warmTemp != null}{@render detail(t('保温温度', 'Keep warm temperature'), `${kettle.warmTemp} °C`)}{/if}
      <p>{t('按水瓶当前模式和设定加热，水温可能达到沸点。', 'The current program can bring the water to a boil.')}</p>
    {:else if pending.op === 'stopHeat'}
      <p>{t('结束当前任务后，可能无法从原进度继续。', 'The current cycle may not be resumable.')}</p>
    {:else}
      <p>{t('确认后将更改这台设备的设置。', 'Confirm to change this appliance’s settings.')}</p>
    {/if}
    {#if isStart}
      <label class="ack"><input type="checkbox" bind:checked={acknowledged} />
        <span>{t('我已确认水量合适、瓶盖盖好，周围无人接触热水或蒸汽。', 'I checked the water level and lid. Everyone is clear of hot water and steam.')}</span>
      </label>
    {/if}
    <div class="buttons">
      <button type="button" onclick={() => pending = null}>{t('取消', 'Cancel')}</button>
      <button type="button" class="primary" disabled={blocked || (isStart && !acknowledged)} onclick={submit}>
        <Check size={15} />{t('确认执行', 'Confirm')}
      </button>
    </div>
  </div>
{:else if d.online === false || d.issue || d.status == null}
  <p class="notice">{d.online === false ? t('设备离线。请检查电源和网络后刷新。', 'Offline. Check power and network, then refresh.')
    : d.issue ? issueText(d.issue, t) : t('未读到设备状态。请检查共享权限，暂时无法控制。', 'Status unavailable. Check sharing permissions. Controls are disabled.')}</p>
{:else}
  <div class="summary">
    <strong>{reading[0]} <small>{reading[1]}</small></strong>
    <span>{reading[1] ? statusText(d, t) : modeText(d, t)}</span>
  </div>
  {#if d.fault || (kettle && d.status === 9)}
    <p class="notice"><TriangleAlert size={15} />{kettle && d.fault === 3
      ? t('检测到干烧，请到设备旁检查。', 'Dry heating detected. Check the appliance in person.')
      : t('设备报告故障，请在米家 App 查看详情。', 'Appliance fault. See Xiaomi Home for details.')}</p>
  {/if}
  {#if kettle}
    {@render selection('waterMode', d.mode)}
    {@render degrees('targetTemp', kettle.target, 100)}
    {@render degrees('warmTemp', kettle.warmTemp, 90)}
    {#if kettle.outlet != null}
      {@render detail(t('出水温度设定', 'Outlet temperature'), `${kettle.outlet} °C`)}
      {@render detail(t('煮沸', 'Boil'), enabled(kettle.boil))}
    {/if}
    {@render detail(t('自动保温', 'Keep warm'), enabled(kettle.warm))}
    {@render detail(t('风冷降温', 'Fan cooling'), enabled(kettle.cooling))}
    {@render detail(t('除氯', 'Dechlorination'), enabled(kettle.dechlorination))}
    {@render detail(t('出水童锁', 'Dispensing child lock'), kettle.childLock == null ? '—'
      : kettle.childLock ? t('已锁定', 'Locked') : t('已解锁', 'Unlocked'))}
    {#if toggles.some(can)}
      <div class="buttons modifiers">
        {#each toggles.filter(can) as op}
          <button type="button" disabled={blocked} onclick={() => review(op)}>{actionText(d, op, t)}</button>
        {/each}
      </div>
    {/if}
  {/if}
  {#if !active || !d.ops.length || (kettle && d.status === 1 && !can('startHeat'))}
    <p class="hint">{t('当前状态、共享权限或安全保护可能限制操作。请到米家 App 核对。', 'Some controls are unavailable. Check status, access and safety restrictions in Xiaomi Home.')}</p>
  {/if}
  {#if commands.some(can)}
    <div class="buttons">
      {#each commands.filter(can) as op}
        <button type="button" class:primary={op === 'startHeat' || op === 'startWash' || op === 'powerOn'}
          disabled={blocked} onclick={() => review(op)}>{actionText(d, op, t)}</button>
      {/each}
    </div>
  {/if}
{/if}

<style>
  .summary, .line, .buttons, button, .ack, .notice { display: flex; align-items: center; gap: 10px; }
  .summary, .line { justify-content: space-between; }
  .summary { border-radius: 14px; padding: 12px 16px; margin-bottom: 8px; background: color-mix(in srgb, var(--mi-accent) 11%, transparent); }
  .summary strong { font-size: 25px; font-variant-numeric: tabular-nums; }
  small { font-size: 14px; }
  .line { min-height: 37px; padding: 4px 0; border-bottom: 1px solid var(--line-border); color: var(--text-muted); }
  b, select { color: var(--text-ink); font-weight: 550; }
  select, button { padding: 7px 11px; border-radius: 9px; background: var(--bg-panel); border: 1px solid var(--line-border-strong); cursor: pointer; }
  select { max-width: 60%; padding: 4px 6px; }
  option { background: var(--bg-solid); }
  .buttons { margin-top: 18px; flex-wrap: wrap; justify-content: flex-end; }
  .modifiers { gap: 6px; justify-content: flex-start; }
  .modifiers button { font-size: 12px; padding: 6px 9px; }
  .primary { background: var(--glass-btn-pri); color: var(--accent-ink); border-color: transparent; }
  button:enabled:hover, select:enabled:hover { border-color: var(--accent-main); }
  :disabled { cursor: default; opacity: .5; }
  .warning, .notice { color: var(--status-warn); }
  .notice, .hint { margin: 10px 0; }
  .hint, .review p { color: var(--text-muted); line-height: 1.65; }
  @media (max-height: 640px) {
    .line { min-height: 33px; padding: 2px 0; }
    .buttons { margin-top: 12px; }
    .summary { padding: 8px 12px; }
  }
  .review h3 { margin: 12px 0 6px; font-size: 18px; font-weight: 650; }
  .review p + p, .ack { margin-top: 14px; }
  .ack { align-items: flex-start; padding: 12px; border-radius: 10px; background: var(--accent-soft); cursor: pointer; }
  input { margin-top: 3px; accent-color: var(--accent-main); }
</style>
