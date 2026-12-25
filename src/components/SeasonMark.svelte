<script lang="ts">
  import type { Motif } from '../lib/seasonal';

  let { motif, size = 26 }: { motif: Motif; size?: number } = $props();
  const id = $props.id();
  const gold = `url(#${id}-gold)`;
  const jade = `url(#${id}-jade)`;
  const scarlet = `url(#${id}-red)`;
</script>

<svg width={size} height={size} viewBox="0 0 40 40" fill="none" aria-hidden="true" class="wd-season-mark">
  <defs>
    <linearGradient id="{id}-gold" x2=".4" y2="1"><stop stop-color="#fff4b0"/><stop offset="1" stop-color="#efa43d"/></linearGradient>
    <linearGradient id="{id}-jade" x2=".3" y2="1"><stop stop-color="#a2f5be"/><stop offset=".6" stop-color="#30bb8c"/><stop offset="1" stop-color="#147569"/></linearGradient>
    <linearGradient id="{id}-red" x2=".7" y2="1"><stop stop-color="#ffae71"/><stop offset=".5" stop-color="#f35845"/><stop offset="1" stop-color="#b22b4b"/></linearGradient>
  </defs>
  {#if motif === 'christmas'}
    <rect x="17.5" y="29" width="5" height="8" rx="1" fill="#cc8954"/>
    {#each [0,1,2] as i}
      <path d="M20 10 35 30q-15 6-30 0Z" transform="translate({i * 4} {-i * 1.8}) scale({1 - i * .2})" fill={jade}/>
    {/each}
    <path d="M13 22q5 4 15-1M10 28q11 4 17-4" stroke="#ffda8c" stroke-width="1.3"/>
    <path fill={gold} d="m20 1 2 4 4.5.7-3.3 3 .9 4.3-4.1-2-4.1 2 .9-4.3-3.3-3L18 5Z"/>
    {#each [[18,17],[24,23],[13,29],[28,28]] as [x,y]}<circle cx={x} cy={y} r="2.1" fill={scarlet}/>{/each}
  {:else if motif === 'lantern'}
    <path stroke="#db5741" stroke-width="2.8" d="M20 26v13m-3-9v7m6-7v7"/>
    <rect x="14" y="4" width="12" height="26" rx="2" fill={gold}/>
    <rect x="4" y="7" width="32" height="20" rx="10" fill={scarlet}/>
    <ellipse cx="20" cy="17" rx="9" ry="10" stroke="#ffe19b" stroke-width="1.1"/>
    <path d="m20 11 4 6-4 6-4-6Z" fill={gold}/>
  {:else if motif === 'moon'}
    <circle cx="19" cy="19" r="15" fill={gold}/><circle cx="12" cy="12" r="3" fill="#fdcf7a"/>
    <path d="M13 35q0-8 6-10-5-9-1-12 3-1 5 10-1-14 4-13 3 1-1 14 5 2 4 7l5 3Z" fill="#fff8e8"/>
    <circle cx="26" cy="28" r="1.2" fill="#87455a"/>
  {:else if motif === 'boat'}
    <path d="M17 5q3-4 6 1l12 22q2 6-5 6H9q-7 0-4-6Z" fill={jade}/>
    <path d="M10 18q8 7 23 8m-4-10L7 30" stroke={gold} stroke-width="3.7"/>
    <path d="M20 22q10-12 10-4t-10 4q-8-12-10-5t10 5l-1 9" stroke="#fff1a8" stroke-width="1.5"/>
  {:else if motif === 'heart'}
    <path d="M20 35C-11 17 9-2 20 11 32-2 50 17 20 35" fill={scarlet}/>
    <path d="M10 16q0-5 5-5" stroke="#ffe9db" stroke-width="2" stroke-linecap="round"/>
    <path d="m32 1 2 6 5 2-5 2-2 5-2-5-5-2 5-2Z" fill={gold}/>
  {:else if motif === 'pumpkin'}
    <path stroke="#65bc6a" stroke-width="4" d="M20 15Q18 6 24 3"/>
    {#each [12,28,20] as x}<ellipse cx={x} cy="23" rx="9" ry="12" fill={gold} stroke="#ec782a" stroke-width="2"/>{/each}
    <path d="m11 22 4-6 3 6Zm11 0 3-6 4 6Zm-12 3 8 2 2 2 2-2 8-2Q20 38 10 25" fill="#612c48"/>
  {:else if motif === 'balloon'}
    <path d="M11 19q-1 8 11 18 8-9 7-18m-7 18-2-17" stroke="#9babbc" stroke-width="1.4"/>
    {#each [[11,16,scarlet],[29,15,jade],[20,11,gold]] as [x,y,c]}<ellipse cx={x} cy={y} rx="7" ry="9" fill={String(c)}/><circle cx={Number(x)-2} cy={Number(y)-3} r="2" fill="#fffa"/>{/each}
  {:else if motif === 'star' || motif === 'fireworks'}
    {#each Array(10) as _,i}<path transform="rotate({i*36} 20 20)" d="M20 2v4" stroke={i%2 ? '#ef6c53' : '#fac567'} stroke-width="2.6" stroke-linecap="round"/>{/each}
    <path fill={motif === 'star' ? scarlet : gold} d="m20 7 4 9 10 1-7.5 6.5L29 33l-9-5-9 5 2-10-7-6 10-1Z"/>
  {:else if motif === 'candle'}
    <path d="M5 25h30Q20 45 5 25" fill="#e48e5d"/><path d="M20 3q17 21 0 21-15 0 0-21" fill={gold}/>
    <path d="M8 36h20m-5 2h10" stroke="#9dcef1" stroke-width="1.5"/>
  {:else if motif === 'autumn' || motif === 'harvest'}
    <path fill={gold} d="m20 3 4 9 5-3-2 11 8-4-1 5 5 1-10 7 1 4-10-2-10 2 1-4-10-7 6-1-1-5 8 4-2-11 5 3Z"/>
    <path d="M20 14v24M11 22l9 6 9-6" stroke="#bb5934" stroke-width="1.7"/>
  {:else if motif === 'willow'}
    <path d="M6 32Q4 7 36 5 35 35 6 32" fill={jade}/><path d="M4 36 28 13" stroke="#24735a" stroke-width="2"/>
  {:else if motif === 'summer'}
    <circle cx="20" cy="20" r="10" fill={gold}/>
    {#each Array(8) as _,i}<path transform="rotate({i*45} 20 20)" d="M20 2v4" stroke="#f3b447" stroke-width="3" stroke-linecap="round"/>{/each}
  {:else if motif === 'winter'}
    {#each Array(6) as _,i}<path transform="rotate({i*60} 20 20)" d="M20 3v17m-5-13 5 5 5-5" stroke="#8bc7fa" stroke-width="2.6" stroke-linecap="round"/>{/each}
  {:else}
    {#each Array(5) as _,i}<ellipse transform="rotate({i*72} 20 20)" cx="20" cy="12" rx="6.8" ry="9" fill={i%2 ? '#ff93b6' : '#ffbad2'}/>{/each}
    <circle cx="20" cy="20" r="6" fill={gold}/>
  {/if}
</svg>
