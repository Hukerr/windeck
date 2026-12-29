<script lang="ts">
  import { AirVent, BatteryCharging, Blinds, Bot, Camera, ChevronRight, Droplets,
    Fan, Heater, HousePlug, Lightbulb, LockKeyhole, MapPin, Plug, Radio,
    Refrigerator, Search, Speaker, Star, Thermometer, ThermometerSun, ToggleRight, Tv,
    UsersRound, WashingMachine, Wind, X } from 'lucide-svelte';
  import { applianceName, metric, modeText, statusText, type Appliance, type Translate } from '../../lib/mijia';
  import { deviceKind, deviceLabel, fieldTitle, fieldValue, headlineField, locationText, matchesRoom, orderedDevices,
    quickDevices, roomKey } from '../../lib/smart-home';

  let { devices, center = false, stale, disabled, t, onOpen, onFavorite, onMore }: {
    devices: Appliance[]; center?: boolean; stale: boolean; disabled: boolean; t: Translate;
    onOpen: (key: string) => void; onFavorite?: (d: Appliance) => void; onMore?: () => void;
  } = $props();

  const glyphs: Record<string, typeof HousePlug> = {
    light: Lightbulb, 'air-conditioner': AirVent, fan: Fan, humidifier: Droplets, 'air-purifier': Wind,
    speaker: Speaker, 'temperature-humidity-sensor': ThermometerSun, washer: WashingMachine,
    kettle: Thermometer, outlet: Plug, curtain: Blinds, vacuum: Bot, lock: LockKeyhole,
    refrigerator: Refrigerator, television: Tv, heater: Heater, sensor: Radio, camera: Camera,
    switch: ToggleRight, powerbank: BatteryCharging,
  };
  let search = $state('');
  let room = $state('');
  let filter = $state('all');
  const pinned = $derived(devices.filter(d => d.favorite));
  const rooms = $derived.by(() => {
    const result = new Map<string, string>();
    for (const d of devices) {
      const caption = locationText(d) || t('未分房间', 'Unassigned');
      result.set(roomKey(d), caption);
    }
    return result;
  });
  const choices = $derived([
    { value: 'all', text: t('全部设备', 'All devices'), match: (_: Appliance) => true },
    { value: 'pinned', text: t('我的收藏', 'Favorites'), match: (d: Appliance) => !!d.favorite },
    { value: 'shared', text: t('共享', 'Shared'), match: (d: Appliance) => !!d.shared },
    { value: 'online', text: t('在线', 'Online'), match: (d: Appliance) => d.online === true },
    { value: 'offline', text: t('离线', 'Offline'), match: (d: Appliance) => d.online === false },
    { value: 'issue', text: t('需关注', 'Attention'), match: (d: Appliance) =>
      !!((d.issue && d.issue !== 'unknownModel') || d.fault || d.washer?.detergentLow || d.washer?.softenerLow) },
  ]);
  const available = $derived(devices.filter(d => matchesRoom(d, rooms.has(room) ? room : '', search, t)));
  const visible = $derived(center
    ? orderedDevices(available.filter(choices.find(c => c.value === filter)!.match))
    : quickDevices(devices));

  function reset() { room = ''; search = ''; filter = 'all'; }
</script>

{#if center}
  <div class="toolbar">
    <div class="search">
      <Search size={15} />
      <input type="text" autocomplete="off" spellcheck="false" bind:value={search}
        aria-label={t('搜索米家设备', 'Search Xiaomi Home')} placeholder={t('搜索设备、型号或房间', 'Find device, model or room')} />
      {#if search}<button type="button" aria-label={t('清空', 'Clear')} onclick={() => search = ''}><X size={14} /></button>{/if}
    </div>
    <label class="rooms">
      <MapPin size={15} />
      <select value={rooms.has(room) ? room : ''} aria-label={t('选择房间', 'Choose room')} onchange={e => room = e.currentTarget.value}>
        <option value="">{t('全部房间', 'All rooms')}</option>
        {#each rooms as [key, name]}<option value={key}>{name}</option>{/each}
      </select>
    </label>
  </div>
  <div class="tabs">
    {#each choices as c}
      {@const count = available.filter(c.match).length}
      {#if c.value !== 'issue' || count || c.value === filter}
        <button type="button" aria-pressed={c.value === filter} onclick={() => filter = c.value}>
          {c.text}<span>{count}</span>
        </button>
      {/if}
    {/each}
  </div>
  {#if filter === 'pinned'}
    <p class="hint">{t('点击星标收藏设备。首页米家组件最多显示 4 台，重新扫码会更换收藏列表。', 'Star a device to pin it. The dashboard shows up to four. A new sign-in starts a new list.')}</p>
  {/if}
{/if}

<div class="devices" class:center>
  {#each visible as d (d.key)}
    {@const kind = deviceKind(d)}
    {@const Icon = glyphs[kind] || HousePlug}
    {@const label = applianceName(d, t)}
    {@const detail = headlineField(d)}
    {@const reading = metric(d, t)}
    {@const power = d.generic?.fields.find(f => f.name === 'on')?.value}
    {@const showMetric = !!detail && power !== false && !d.fault && !d.issue && d.online !== false}
    {@const showConnection = stale || (d.online && (!d.generic || showMetric || typeof power === 'boolean' || d.issue || d.fault))}
    {@const place = locationText(d)}
    {@const warning = !!(d.fault || (d.issue && d.issue !== 'unknownModel'))}
    {@const starLabel = d.favorite ? t('取消收藏', 'Unpin') : t('收藏设备', 'Pin device')}
    <article class:quiet={d.online === false || stale} class:warning data-kind={kind}>
      <button class="tile" type="button" disabled={disabled} title={label} onclick={() => onOpen(d.key)}>
        <span class="name">
          <span class="glyph"><Icon size={center ? 21 : 16} strokeWidth={1.8} /></span>
          <span class="caption"><strong>{label}</strong>
            {#if center}<span class="place" title={place}>{#if d.shared}<UsersRound size={12} />{t('共享', 'Shared')}{place ? ' · ' : ''}{/if}{place || (d.shared ? '' : deviceLabel(d, t))}</span>{/if}
          </span>
          {#if !center}<ChevronRight size={15} />{/if}
        </span>
        <span class="bottom">
          <span class="reading" class:number={!!reading[1]}>
            {#if d.online === false || d.issue || d.fault}{statusText(d, t)}
            {:else if showMetric && detail}
              {fieldValue(detail, t)}
            {:else}
              {#if d.washer && reading[1]}<small>{t('剩余', '')}</small>{/if}
              {reading[0]}{#if reading[1]}<small>{reading[1]}{d.washer ? t('', ' left') : ''}</small>{/if}
            {/if}
          </span>
          {#if center && showConnection}
            <span class="state" class:online={!stale}>
              {stale ? t('上次读数', 'Last read') : t('在线', 'Online')}
            </span>
          {/if}
        </span>
        <span class="sub">
          {#if stale}{center ? deviceLabel(d, t) : t('上次读数', 'Last reading')}
          {:else if d.issue === 'unknownModel'}{t('暂无匹配规格', 'No matching specification')}
          {:else if d.online === false || d.issue}{deviceLabel(d, t)}
          {:else if d.generic}
            {#if d.readonly}{t('只读', 'Read only')}
            {:else if !d.generic.loaded}{t('查看设备功能', 'Explore features')}
            {:else if showMetric && detail}{fieldTitle(detail, d.generic.fields, t)} · {deviceLabel(d, t)}
            {:else}{deviceLabel(d, t)}{/if}
          {:else}
            {reading[1] ? statusText(d, t) : modeText(d, t)}
            {#if d.kettle?.warm && d.kettle.warmTemp != null} · {t('设定', 'Set to')} {d.kettle.warmTemp} °C{/if}
            {#if d.washer?.detergentLow || d.washer?.softenerLow}<span class="warning"> · {t('耗材不足', 'Low supplies')}</span>{/if}
          {/if}
        </span>
      </button>
      {#if center}
        <button type="button" class="star" title={starLabel} aria-label={starLabel + ' · ' + label}
          aria-pressed={!!d.favorite} disabled={disabled || stale} onclick={() => onFavorite?.(d)}>
          <Star size={17} fill={d.favorite ? 'currentColor' : 'none'} />
        </button>
      {/if}
    </article>
  {/each}
</div>
{#if !center}
  <button class="more" type="button" aria-haspopup="dialog" disabled={disabled} onclick={onMore}>
    {pinned.length ? t('已收藏', 'Favorites') + ' ' + pinned.length + ' · ' : ''}{t('全部设备', 'All devices')} {devices.length}<ChevronRight size={14} />
  </button>
{:else if !visible.length}
  <div class="empty">
    {filter === 'pinned' && !pinned.length ? t('还没有收藏，点击设备右上角的星标即可添加。', 'Use the star on a device to add a favorite.') : t('没有符合条件的设备', 'No matching devices')}
    <button type="button" onclick={reset}>{t('查看全部设备', 'Show all devices')}</button>
  </div>
{/if}

<style>
  button, select { cursor: pointer; }
  button:disabled { cursor: default; }
  .toolbar, .tabs, .toolbar > *, .tabs button, .name, .bottom, .place, .state, .more { display: flex; gap: 8px; align-items: center; }
  .toolbar { gap: 10px; flex-wrap: wrap; }
  .toolbar > * { background: var(--bg-panel); border-radius: 11px; border: 1px solid var(--line-border-strong); min-width: 0; padding: 0 12px; height: 38px; color: var(--text-muted); }
  .toolbar > *:focus-within { border-color: var(--accent-main); }
  .search { flex: 1 1 210px; }
  .search input { min-width: 0; width: 100%; height: 100%; outline: none; color: var(--text-ink); }
  .rooms { max-width: min(100%, 260px); }
  .rooms select { min-width: 0; height: 100%; outline: none; color: var(--text-ink); text-overflow: ellipsis; }
  option { color: var(--text-ink); background: var(--bg-solid); }
  .more:hover { color: var(--accent-main); }
  .tabs { margin: 16px 0 2px; flex-wrap: wrap; gap: 5px; }
  .tabs button { padding: 7px 13px; border-radius: 20px; color: var(--text-muted); font-weight: 550; }
  .tabs button:hover { background: var(--bg-panel-alt); }
  .tabs button[aria-pressed=true] { background: var(--accent-soft); color: var(--accent-main); }
  .tabs button span { font-size: 12px; opacity: .84; }
  .devices { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(172px, 100%), 1fr)); gap: 10px; margin-top: 12px; }
  .devices:not(.center) { grid-template-columns: repeat(auto-fit, minmax(min(172px,100%),1fr)); }
  .center { grid-template-columns: repeat(auto-fill, minmax(min(246px, 100%), 1fr)); gap: 14px; margin-top: 16px; }
  article { --tone: var(--mi-accent); position: relative; min-width: 0; }
  article[data-kind=light] { --tone: #d69218; }
  article[data-kind=speaker], article[data-kind=vacuum] { --tone: #9468e0; }
  article[data-kind=washer], article[data-kind=air-conditioner], article[data-kind=temperature-humidity-sensor] { --tone: #318af2; }
  .tile { display: block; width: 100%; height: 100%; text-align: left; padding: 13px; border-radius: 14px;
    border: 1px solid var(--line-border); background: linear-gradient(130deg, color-mix(in srgb, var(--tone) 10%, transparent), transparent 84%), var(--bg-panel); }
  .center .tile { padding: 17px 18px; border-radius: 18px; box-shadow: inset 0 1px #ffffff0d, 0 3px 10px #00000005; }
  .tile:hover:enabled { border-color: color-mix(in srgb, var(--tone) 55%, var(--line-border)); }
  .quiet .tile { background: var(--bg-panel); color: var(--text-muted); }
  .quiet { --tone: var(--text-subtle) !important; }
  .center .name { padding-right: 22px; gap: 11px; }
  .glyph, .star { flex: none; display: grid; place-items: center; }
  .glyph { color: color-mix(in srgb, var(--tone) 72%, var(--text-ink)); }
  .center .glyph { background: color-mix(in srgb, var(--tone) 13%, transparent); width: 39px; height: 39px; border-radius: 13px; }
  .caption { min-width: 0; flex: 1; }
  strong, .sub, .place, .reading { display: block; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  strong { font-weight: 610; }
  .center strong { font-size: 14px; }
  .sub, .place, .hint, .state { color: var(--text-subtle); font-size: 12px; }
  .place { margin-top: 3px; }
  .place :global(svg) { display: inline; margin-right: 4px; vertical-align: -1px; }
  .bottom { justify-content: space-between; margin: 12px 0 2px; min-height: 31px; }
  .center .bottom { margin: 20px 0 4px; }
  .reading { font-variant-numeric: tabular-nums; font-size: 19px; font-weight: 640; line-height: 1.25; }
  .center .reading { font-size: 22px; }
  .reading.number { font-size: 26px; }
  small { font-size: 13px; margin: 0 3px; font-weight: 500; }
  .state { flex: none; gap: 5px; }
  .state::before { content: ''; width: 6px; height: 6px; border-radius: 50%; background: var(--text-subtle); }
  .online::before { background: var(--status-ok); }
  .star { position: absolute; right: 7px; top: 10px; width: 34px; height: 34px; color: var(--text-subtle); border-radius: 50%; }
  .star:hover { background: var(--bg-track); }
  .star[aria-pressed=true] { color: #e5a412; }
  .more, .hint { margin: 12px 0 0; font-size: 12px; color: var(--text-muted); }
  .empty { text-align: center; padding: 44px 14px; color: var(--text-muted); }
  .empty button { display: block; margin: 14px auto; color: var(--accent-main); }
  .warning .reading, span.warning { color: var(--status-danger); }
  @container (max-width: 530px) {
    .toolbar { gap: 8px; } .search { flex-basis: 100%; }
    .rooms { flex: 1; max-width: none; }
    .tabs button { font-size: 12px; padding: 5px 9px; }
    .center { gap: 10px; grid-template-columns: repeat(auto-fill, minmax(min(206px, 100%), 1fr)); }
    .center .tile { padding: 14px; }
  }
</style>
