<script lang="ts">
  let { class: className = '' }: { class?: string } = $props();
</script>

<!-- Original scalable artwork: one landscape on the host and the handheld. -->
<svg class={className} viewBox="0 0 372 220" fill="none" aria-hidden="true">
  <defs>
    <linearGradient id="deck-sky" x2=".9" y2="1">
      <stop stop-color="#163375"/><stop offset=".42" stop-color="#2e74b8"/>
      <stop offset=".74" stop-color="#60d6dc"/><stop offset="1" stop-color="#bdffd9"/>
    </linearGradient>
    <linearGradient id="deck-case" x2=".22" y2="1">
      <stop stop-color="#424d65"/><stop offset="1" stop-color="#151d31"/>
    </linearGradient>
    <linearGradient id="deck-glow" x2="0" y2="1">
      <stop stop-color="#fefad1"/><stop offset="1" stop-color="#ffbd82"/>
    </linearGradient>
    <g id="deck-picture">
      <rect width="230" height="132" fill="url(#deck-sky)"/>
      <circle cx="144" cy="61" r="36" fill="#96f6ff" opacity=".14"/>
      <circle cx="144" cy="61" r="22" fill="url(#deck-glow)"/>
      <path fill="#418caf" d="m0 58 22-13 22 12 17-20 15 17 10-3 34 26 22-7 18 4 32-33 38 13v78H0Z"/>
      <path fill="#acf1ef" d="m51 49 10-12 9 10-7-3-2 4-3-3Zm127 7 14-15 20 7-19-2-3 5-4-3Z"/>
      <path fill="#235791" d="m0 49 20 8 30 24 41 14 38-4 18 4 37-25 25-13 21-18v93H0Z"/>
      <path fill="#50cdd8" d="m68 93 63-6 53 3-28 6 11 4-79 15Z"/>
      <path fill="#dfffcc" d="m127 91 28-1-11 2Zm-8 4h19l-23 2Z"/>
      <path fill="#133965" d="M0 56q55 30 92 41l64 22 74-44v57H0Z"/>
      <path fill="#081e40" d="m0 72 12 6 4-20 3 16 3-3 2 13 8 4 4-16 4 18 21 11 6-20 6 23 27 13 58 6 28-28 3-13 2 9 39-26v67H0Z"/>
      <path stroke="#b1eeff" stroke-linecap="round" d="M30 23h1m42-13h.5m5 18h1m19-2h1m57-9h1m41 10h1M54 22l.2 4m-2-2h4m82-7L116 27"/>
    </g>
    <clipPath id="deck-tv"><rect x="19" y="14" width="230" height="132" rx="5"/></clipPath>
  </defs>
  <ellipse cx="188" cy="203" rx="160" ry="9" fill="#1b3774" opacity=".11"/>
  <path fill="#627d9d" d="M117 151h33l4 23 22 5v4H91v-4l22-5z"/>
  <path stroke="#b1d3e1" stroke-width="2" d="M91 179h85"/>
  <rect x="12" y="7" width="244" height="150" rx="12" fill="url(#deck-case)" stroke="#718eaf" stroke-width="2"/>
  <g clip-path="url(#deck-tv)"><use href="#deck-picture" x="19" y="14"/></g>
  <circle cx="134" cy="151" r="1.4" fill="#66f2ce"/>
  <g transform="translate(263 47)" stroke="var(--accent-main)" stroke-linecap="round" stroke-width="4">
    <path d="M12 9q19-16 38 0M19 17q12-10 24 0M27 25q4-3 8 0"/>
  </g>
  <g transform="translate(135 111) rotate(-4 109 48)">
    <rect y="4" width="222" height="96" rx="24" fill="#0d1423"/>
    <rect width="222" height="94" rx="23" fill="url(#deck-case)" stroke="#637995" stroke-width="1.8"/>
    <rect x="42" y="5" width="138" height="84" rx="6" fill="#0b1225"/>
    <use href="#deck-picture" transform="translate(47 10) scale(.556 .56)"/>
    <g fill="#162134" stroke="#8294a9" stroke-width="1.4"><circle cx="24" cy="24" r="11"/><circle cx="199" cy="58" r="11"/></g>
    <g fill="#364157"><circle cx="24" cy="24" r="7"/><circle cx="199" cy="58" r="7"/></g>
    <path stroke="#141b2c" stroke-width="7" stroke-linecap="round" d="M13 58h18m-9-9v18"/>
    <circle cx="199" cy="15" r="4" fill="#88dcff"/><circle cx="208" cy="24" r="4" fill="#f8a48b"/>
    <circle cx="190" cy="24" r="4" fill="#81acff"/><circle cx="199" cy="33" r="4" fill="#83e3b4"/>
  </g>
</svg>

<style>
  svg { display: block; width: 100%; filter: drop-shadow(0 12px 14px #061d4f24); }
</style>
