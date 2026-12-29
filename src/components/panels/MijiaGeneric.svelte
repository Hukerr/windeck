<script lang="ts">
  import { ArrowRight, Check, MapPin, ShieldCheck } from 'lucide-svelte';
  import { issueText, statusText, type Adjustment, type Appliance, type HomeField, type Translate } from '../../lib/mijia';
  import { deviceLabel, fieldTitle, fieldValid, fieldValue, colorHex, locationText, unitText } from '../../lib/smart-home';

  let { device, t, blocked, onChange, onEdit }: {
    device: Appliance; t: Translate; blocked: boolean;
    onChange: (change: Adjustment) => void; onEdit: () => void;
  } = $props();
  const fields = $derived(device.generic?.fields ?? []);
  const editable = $derived(fields.filter(f => f.writable));
  const readings = $derived(fields.filter(f => !f.writable && !f.action));
  const protectedMode = $derived(device.generic?.guarded || device.readonly || device.online !== true);
  const unavailable = $derived(blocked || protectedMode || !!device.issue || !device.revision);
  const reason = $derived(device.online === false ? t('设备离线。连接恢复后，请刷新设备。', 'Device offline. Refresh once it reconnects.')
    : device.issue ? issueText(device.issue, t)
    : device.readonly ? t('此账号对该设备只有查看权限。', 'Your account has read-only access.')
    : device.online === null ? t('在线状态未知，仅显示读数。', 'Connection unknown. Readings only.')
    : !fields.length ? t('这个型号尚未提供可显示的标准属性。', 'No supported properties for this model yet.')
    : protectedMode ? t('保护已开启、设备有故障或安全状态不完整，仅显示读数。', 'Protection, a fault or missing safety readings prevent changes.')
    : !editable.length ? t('目前仅展示此设备可读取的状态。', 'Only readings are available for this device.')
    : device.generic?.type === 'air-conditioner' ? t('通用面板仅在制冷、送风或除湿模式下调节，不开启制热。', 'Adjustments are limited to cooling, fan and dry modes.')
    : '');
  let pending = $state<{ id: number; value: number | boolean; revision: string } | null>(null);
  const active = $derived(pending && pending.revision === device.revision ? editable.find(x => x.id === pending!.id) : null);

  function stage(f: HomeField, value: number | boolean) {
    if (unavailable) return;
    onEdit();
    pending = value === f.value ? null : { id: f.id, value, revision: device.revision };
  }
  function commit() {
    if (!pending || unavailable || !active || !fieldValid(active, pending.value)) return;
    const change = { key: device.key, revision: pending.revision, field: pending.id, value: pending.value };
    pending = null;
    onChange(change);
  }
</script>

<div class="generic">
  <div class="identity">
    <strong>{statusText(device, t)}</strong>
    <div>{deviceLabel(device, t)}{#if device.shared}{' · '}{t('共享设备', 'Shared')}{/if}</div>
    {#if locationText(device)}<div class="place"><MapPin size={13} />{locationText(device)}</div>{/if}
  </div>
  {#if reason}<p class="hint">{reason}</p>{/if}
  {#if editable.length && !protectedMode}
    <h3>{t('可调节', 'Controls')}</h3>
    {#each editable as f (f.id)}
      {@const selected = pending?.id === f.id && !!active}
      {@const current = selected && pending ? pending.value : f.value}
      {@const label = fieldTitle(f, fields, t)}
      <div class="field" class:selected data-field={f.name}>
        <div class="line">
          <span>{f.action ? t('播放控制', 'Playback') : label}</span>
          {#if f.action}
            <button type="button" class="choice" disabled={unavailable} onclick={() => stage(f, true)}>{label}</button>
          {:else if typeof f.value === 'boolean'}
            <button class="switch" type="button" role="switch" aria-label={label} aria-checked={!!current}
              disabled={unavailable} onclick={() => stage(f, !current)}><span></span></button>
          {:else if f.choices.length}
            <select aria-label={label} disabled={unavailable} value={current} onchange={e => stage(f, Number(e.currentTarget.value))}>
              {#each f.choices as [value]}
                <option value={value}>{fieldValue(f, t, value)}</option>
              {/each}
            </select>
          {:else if f.name === 'color' && f.unit === 'rgb'}
            <div class="row">
              <strong>{colorHex(Number(current))}</strong>
              <input type="color" aria-label={label} value={colorHex(Number(current))} disabled={unavailable}
                oninput={e => stage(f, parseInt(e.currentTarget.value.slice(1), 16))} />
            </div>
          {:else if f.range}
            <div class="row">
              <input type="number" aria-label={label + t('数值', ' value')} value={current}
                min={f.range[0]} max={f.range[1]} step={f.range[2]} disabled={unavailable}
                onchange={e => {
                  const value = e.currentTarget.valueAsNumber;
                  if (Number.isFinite(value)) stage(f, value);
                  else e.currentTarget.value = String(current);
                }} />
              <span>{unitText(f)}</span>
            </div>
          {/if}
        </div>
        {#if f.range && f.name !== 'color'}
          <div class="row slider">
            <small>{f.range[0]}</small>
            <input type="range" aria-label={label} aria-valuetext={fieldValue(f, t, current)}
              value={current} min={f.range[0]} max={f.range[1]} step={f.range[2]}
              disabled={unavailable} oninput={e => stage(f, e.currentTarget.valueAsNumber)} />
            <small>{f.range[1]}</small>
          </div>
        {/if}
        {#if selected && pending}
          {@const valid = fieldValid(f, pending.value)}
          <div class="review" data-mi-review>
            {#if valid}
              <div class="row" role="status">
                <ShieldCheck size={15} />
                {#if f.action}{t('确认执行', 'Confirm')} · {label}
                {:else}{fieldValue(f, t)}<ArrowRight size={14} /><strong>{fieldValue(f, t, pending.value)}</strong>{/if}
              </div>
            {:else}<p role="alert">{issueText('range', t)}</p>{/if}
            <div class="row">
              <button type="button" onclick={() => pending = null}>{t('取消', 'Cancel')}</button>
              <button type="button" class="apply" disabled={!valid || unavailable} onclick={commit}>
                <Check size={14} />{t('确认发送', 'Confirm')}
              </button>
            </div>
          </div>
        {/if}
      </div>
    {/each}
    <p class="hint">{t('一次调整一项。确认前只预览，切到另一项会丢弃本次选择。', 'Preview one change at a time. Selecting another control discards the preview.')}</p>
  {/if}
  {#if readings.length}
    <h3>{t('设备读数', 'Readings')}</h3>
    <dl>
      {#each readings as f (f.id)}
        <div class="line readonly"><dt>{fieldTitle(f, fields, t)}</dt><dd>{fieldValue(f, t)}</dd></div>
      {/each}
    </dl>
  {/if}
</div>

<style>
  .identity { padding: 16px 18px; background: linear-gradient(110deg, color-mix(in srgb, var(--mi-accent) 15%, transparent), var(--bg-panel)); border-radius: 16px; display: grid; gap: 5px; grid-template-columns: minmax(0,1fr) auto; align-items: center; }
  .identity strong { font-size: 22px; letter-spacing: -.02em; }
  .place { grid-column: 1/-1; color: var(--text-muted); font-size: 12px; overflow-wrap: anywhere; }
  .line, .row, .review, .place, .apply { display: flex; align-items: center; gap: 8px; }
  .line, .review { justify-content: space-between; flex-wrap: wrap; }
  h3 { font-size: 13px; font-weight: 620; margin: 16px 0 7px; }
  .field, dl { background: var(--bg-panel); border: 1px solid var(--line-border); border-radius: 13px; }
  .field { padding: 11px 14px; margin-bottom: 7px; }
  .selected { border-color: var(--accent-main); }
  .readonly { padding: 10px 14px; }
  .readonly + .readonly { border-top: 1px solid var(--line-border); }
  dt, .hint { color: var(--text-muted); }
  dd, strong { font-weight: 600; font-variant-numeric: tabular-nums; overflow-wrap: anywhere; }
  .hint { font-size: 12px; margin-top: 10px; line-height: 1.6; }
  button, select, input:not([type=number]) { cursor: pointer; }
  select, input[type=number], .choice, .review button { font-size: 13px; padding: 5px 10px; border-radius: 9px; border: 1px solid var(--line-border-strong); background: var(--bg-solid); color: var(--text-ink); }
  select { max-width: 63%; }
  input[type=number] { width: 86px; text-align: right; }
  .slider { margin-top: 10px; color: var(--text-subtle); font-variant-numeric: tabular-nums; }
  input[type=range] { flex: 1; min-width: 0; accent-color: var(--accent-main); }
  .switch { width: 40px; height: 23px; border-radius: 20px; padding: 3px; background: color-mix(in srgb, var(--text-subtle) 58%, transparent); }
  .switch span { display: block; border-radius: 50%; width: 17px; height: 17px; background: white; box-shadow: 0 1px 3px #0002; }
  .switch[aria-checked=true] { background: var(--mi-accent); }
  .switch[aria-checked=true] span { margin-left: auto; }
  .review { padding-top: 10px; border-top: 1px solid var(--line-border); margin-top: 12px; overflow-wrap: anywhere; }
  .review .row { flex-wrap: wrap; }
  .review button.apply { background: var(--glass-btn-pri); color: var(--accent-ink); }
  :disabled { opacity: .55; cursor: default; }
</style>
