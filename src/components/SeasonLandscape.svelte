<script lang="ts">
  import type { Decoration } from '../lib/seasonal';
  import SeasonMark from './SeasonMark.svelte';

  let { look }: { look: Decoration } = $props();
  const id = $props.id();
  const winter = $derived(look.season === 'winter');
  const christmas = $derived(look.motif === 'christmas');
  const moon = $derived(look.motif === 'moon');
  const lanterns = $derived(look.motif === 'lantern');
  const flowers = $derived(look.season === 'spring' || look.motif === 'flower');
  const leaves = $derived(flowers ? '#f9b1c1' : look.season === 'autumn' ? '#ffad59' : '#70dcc2');
  const pines = [[2,40],[13,53],[23,29],[36,39],[45,23],[94,25],[104,34],[121,23],[135,35],[158,29],[196,39],[213,60],[228,48],[237,74]];
</script>

<!-- Fills only the space left over after all navigation items, including the expanded drawer. -->
<div class="landscape" aria-hidden="true">
  <svg viewBox="0 0 240 166" preserveAspectRatio="xMidYMax slice" fill="none">
    <defs>
      <linearGradient id="{id}-sky" x2="0" y2="1">
        <stop stop-color="var(--season-light)" stop-opacity="0"/>
        <stop offset=".62" stop-color="var(--season-light)" stop-opacity=".22"/>
        <stop offset="1" stop-color="var(--season-glint)" stop-opacity=".38"/>
      </linearGradient>
      <radialGradient id="{id}-glow">
        <stop stop-color="#fff2ac" stop-opacity=".6"/><stop offset="1" stop-color="#ffd681" stop-opacity="0"/>
      </radialGradient>
      <linearGradient id="{id}-bank" x2=".25" y2="1">
        <stop stop-color={winter ? '#c1e9f4' : 'var(--season-light)'} stop-opacity=".69"/>
        <stop offset="1" stop-color="var(--land)" stop-opacity=".24"/>
      </linearGradient>
      <linearGradient id="{id}-bough" x2=".8" y2=".5">
        <stop stop-color="#4db596"/><stop offset="1" stop-color="#125653"/>
      </linearGradient>
      <path id="{id}-pine" d="M0-55l6 17-3-1 8 14-5-1 8 15-5-2 9 13h-36l9-13-5 2 8-15-5 1 8-14-3 1Z"/>
      <path id="{id}-shine" d="M0-6 1.1-1.1 6 0 1.1 1.1 0 6-1.1 1.1-6 0-1.1-1.1Z"/>
    </defs>
    <path fill="url(#{id}-sky)" d="M0 0h240v166H0Z"/>
    <circle cx="74" cy="74" r="57" fill="url(#{id}-glow)"/>
    {#if winter && !lanterns}
      <path d="M77 51a17 17 0 1 0 14 26 18 18 0 0 1-14-26" fill="#ffedb8"/>
    {:else}
      <circle cx="74" cy="74" r={moon ? 29 : 17} fill="#ffeaab"/>
    {/if}
    {#each [[107,36,1],[23,64,.75],[53,87,.5],[126,79,.65],[210,42,1.2],[194,66,.6],[46,36,.6]] as [x,y,k]}
      <use href="#{id}-shine" transform="translate({x} {y}) scale({k})" fill="#fff0bf"/>
    {/each}
    <path fill="var(--land)" opacity=".34" d="M0 81 28 99 39 91 54 100 87 80 98 85 118 71 162 108 189 84 210 95 240 74V166H0Z"/>
    <path fill="var(--land)" opacity=".6" d="M0 94Q39 97 86 113T177 110L240 83V166H0Z"/>
    {#if winter}
      <path d="m96 87 22-16 25 21-19-9-4 5-5-8-9 8 1-4Zm-40 12 31-19 9 5-8 1-5 5-2-3Z" fill="#c4ebff" opacity=".71"/>
    {/if}
    <g fill="var(--land)">
      {#each pines as [x,h]}
        <use href="#{id}-pine" transform="translate({x} {123-x%4}) scale({h/65} {h/55})"/>
      {/each}
    </g>
    <path d="M0 109Q32 125 95 121T240 111V166H0Z" fill="url(#{id}-bank)"/>
    <g transform="translate(40,97)">
      <path d="M0 10 12 0 37 0 47 10V26H0Z" fill="var(--land)"/>
      <path d="M27 0v-6h5v6M12 0 23 10v16H0V10Z" fill="#376075"/>
      <path d="m-2 11 14-12h25l12 12H23L12 1Z" fill={winter ? '#daedf4' : '#dfa374'}/>
      <path d="M5 13h5v6H5ZM13 13h5v6h-5ZM28 14h5v5h-5ZM38 14h5v5h-5Z" fill="#ffe5a3"/>
      <circle cx="12" cy="16" r="19" fill="url(#{id}-glow)" opacity=".7"/>
      <path d="M30-8Q26-13 32-17T33-31" stroke="white" stroke-opacity=".35" stroke-width="2.5" stroke-linecap="round"/>
    </g>
    <path d="M0 130Q22 111 80 128T240 120V166H0Z" fill="url(#{id}-bank)"/>
    {#if christmas || (winter && !lanterns)}
      <path d="M166 74v69" stroke="#785543" stroke-width="7"/>
      {#each [0,1,2,3] as tier}
        <g transform="translate(166 {133-tier*16}) scale({1-tier*.148})">
          <path d="M0-48Q-11-17-41-2Q-8 10 0 5 18 9 41-2 13-21 0-48" fill="url(#{id}-bough)"/>
          <path d="M-41-2Q-18-12 0-48-8-25-19-13L-16-14-28-3-25-8Z" fill="#d8fff0" opacity=".77"/>
          {#if christmas}
            <path d="M-28-10Q-4 0 23-15" stroke="#fbd176" stroke-width="1.5"/>
            {#each [[-19,-7],[-6,-8],[8,-11],[20,-14],[1,-21]] as [x,y], i}
              <circle cx={x} cy={y} r="2.8" fill={i%2 ? '#ff6956' : '#ffdf76'}/>
              <circle cx={x} cy={y} r="7" fill="url(#{id}-glow)"/>
            {/each}
          {/if}
        </g>
      {/each}
      {#if christmas}
        <circle cx="166" cy="52" r="27" fill="url(#{id}-glow)"/>
        <path d="m166 40 3.5 8.5 9 1-7 6 2 9-7.5-4.5-7.5 4.5 2-9-7-6 9-1Z" fill="#ffde81"/>
        <path d="M128 129h19v16h-19zm58 4h13v12h-13z" fill="#da6355"/>
        <path d="M136 129h3v16h-3zm55 4h3v12h-3zm-44 5h14v8h-14z" fill="#ffdc8f"/>
      {/if}
    {:else if lanterns}
      {#each [[137,34,49],[185,52,35],[216,33,19]] as [x,y,s]}
        <path d="M{x+s/2} 0V{y+s*.25}" stroke="#fcac64" stroke-width="1.2"/>
        <circle cx={x+s/2} cy={y+s/2} r={s*.88} fill="url(#{id}-glow)"/>
        <svg {x} {y} width={s} height={s}><SeasonMark motif="lantern" size={s}/></svg>
      {/each}
    {:else}
      <path d="M189 143q-7-19-4-40L163 81l22 15-3-27 6 19 19-21-17 30q-3 16 7 46Z" fill="var(--land)"/>
      {#each [[166,73,27],[149,85,17],[197,74,31],[211,84,17],[181,61,27],[162,58,14],[211,65,13]] as [x,y,r], i}
        <circle cx={x} cy={y} r={r} fill={leaves} opacity={.32+i*.06}/>
      {/each}
      {#each Array(44) as _,i}
        <ellipse cx={150+i*73%63} cy={53+i*13%36} rx="3.6" ry="2.2" fill={i%3 ? leaves : '#fff3ba'} opacity=".81"/>
      {/each}
    {/if}
    {#if look.motif !== look.season && !christmas && !lanterns}
      <svg x="90" y="94" width="41" height="41"><SeasonMark motif={look.motif} size={41}/></svg>
    {/if}
    <path d="M0 139Q43 126 92 142T240 134V166H0Z" fill="url(#{id}-bank)"/>
    {#each Array(winter ? 56 : 24) as _,i}
      <circle cx={(i*57+11)%239} cy={(i*37+3)%123+26} r={.5+i%4*.29} fill={winter ? '#effaff' : leaves} opacity={.38+i%5*.1}/>
    {/each}
  </svg>
</div>

<style>
  .landscape {
    container-type: size;
    position: relative;
    min-height: 0;
    flex: 1 0 0;
    margin: 0 -.625rem;
    overflow: hidden;
    pointer-events: none;
    --land: color-mix(in srgb, var(--season-light) 28%, #10263a);
  }
  .landscape > svg {
    position: absolute;
    inset: auto 0 0;
    width: 100%;
    height: min(70cqw, 100cqh);
    mask-image: linear-gradient(transparent, #000 30%, #000 92%, transparent);
  }
  @container (height < 115px) {
    .landscape > svg { display: none; }
  }
  @media (forced-colors: active) { .landscape { display: none; } }
</style>
