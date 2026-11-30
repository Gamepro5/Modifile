<script lang="ts">
  // An icon from an index, or a coloured tile with an initial when there is
  // none or it fails to load — never a broken image.
  let {
    src,
    label,
    size = 40,
    radius = 8,
    badge = null,
    contain = false,
  }: {
    src?: string | null;
    label: string;
    size?: number;
    radius?: number;
    badge?: string | null;
    /// Show the whole image rather than cropping it to fill — for logos,
    /// which are useless with their edges cut off.
    contain?: boolean;
  } = $props();
  let failed = $state(false);

  const hue = $derived(
    [...label].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7),
  );
  // Up to three initials, because one or two cannot tell apart the names that
  // actually collide: "WoW Classic Era" and "WoW Classic (progression)" are
  // both "W", and both "WC". A single word gives its first two letters.
  const initial = $derived.by(() => {
    const words = label.split(/[^A-Za-z0-9]+/).filter(Boolean);
    if (words.length === 0) return "?";
    if (words.length === 1) return words[0].slice(0, 2).toUpperCase();
    return words.slice(0, 3).map((w) => w[0]).join("").toUpperCase();
  });
  // Smaller text for more letters, so three still fit the tile.
  const scale = $derived(initial.length >= 3 ? 0.3 : initial.length === 2 ? 0.36 : 0.42);
</script>

<span class="thumb" style:width="{size}px" style:height="{size}px">
  {#if src && !failed}
    <img
      class="icon-img"
      class:contain
      {src}
      alt=""
      loading="lazy"
      draggable="false"
      style:width="100%"
      style:height="100%"
      style:border-radius="{radius}px"
      onerror={() => (failed = true)}
    />
  {:else}
    <div
      class="icon-img icon-fallback"
      style:width="100%"
      style:height="100%"
      style:border-radius="{radius}px"
      style:font-size="{Math.round(size * scale)}px"
      style:background="hsl({hue} 45% 32%)"
    >
      {initial}
    </div>
  {/if}
  {#if badge}
    <span class="badge" style:font-size="{Math.max(11, Math.round(size * 0.2))}px">{badge}</span>
  {/if}
</span>

<style>
  .thumb { position: relative; display: inline-block; flex: none; }
  /* A logo sits whole on a plain tile, with a little room around it. */
  .contain { object-fit: contain; padding: 4px; background: var(--card); }
  /* Which edition this is, for editions that share artwork. */
  .badge {
    position: absolute; left: 50%; bottom: 3px; transform: translateX(-50%);
    padding: 0 5px; border-radius: 5px; line-height: 1.35;
    background: rgba(10, 12, 15, 0.85); color: #fff; font-weight: 700;
    white-space: nowrap; pointer-events: none;
  }
</style>
