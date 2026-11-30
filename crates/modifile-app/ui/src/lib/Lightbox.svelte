<script lang="ts">
  // A picture full size over the window. Click outside it, press Escape or
  // the close button to go back; arrows step through the rest.
  import { ui } from "./state.svelte";
  import Icon from "./Icon.svelte";

  const box = $derived(ui.lightbox);
  const many = $derived((box?.images.length ?? 0) > 1);

  function close() {
    ui.lightbox = null;
  }
  function step(by: number) {
    if (!ui.lightbox) return;
    const n = ui.lightbox.images.length;
    ui.lightbox.index = (ui.lightbox.index + by + n) % n;
  }
  function onKey(e: KeyboardEvent) {
    if (!ui.lightbox) return;
    if (e.key === "Escape") close();
    else if (e.key === "ArrowRight") step(1);
    else if (e.key === "ArrowLeft") step(-1);
    else return;
    e.preventDefault();
    e.stopPropagation();
  }
</script>

<svelte:window onkeydown={onKey} />

{#if box}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <div class="lightbox" role="dialog" aria-modal="true" aria-label="Picture" tabindex="-1" onclick={close}>
    <img src={box.images[box.index]} alt="" onclick={(e) => e.stopPropagation()} role="presentation" />
    <button class="icon ghost close" title="Close (Esc)" onclick={close}><Icon name="x" size={22} /></button>
    {#if many}
      <button class="icon ghost nav prev" title="Previous (←)" onclick={(e) => { e.stopPropagation(); step(-1); }}>
        <Icon name="back" size={26} />
      </button>
      <button class="icon ghost nav next" title="Next (→)" onclick={(e) => { e.stopPropagation(); step(1); }}>
        <Icon name="chevron" size={26} />
      </button>
      <span class="count small">{box.index + 1} / {box.images.length}</span>
    {/if}
  </div>
{/if}

<style>
  .lightbox {
    position: fixed; inset: 0; z-index: 90; display: grid; place-items: center;
    background: rgba(6, 7, 10, 0.88); animation: fade 0.12s ease-out; cursor: zoom-out;
  }
  img {
    max-width: calc(100vw - 160px); max-height: calc(100vh - 100px); object-fit: contain;
    border-radius: 10px; box-shadow: 0 20px 60px rgba(0, 0, 0, 0.6); cursor: default;
  }
  button { position: fixed; color: var(--text); background: rgba(20, 22, 28, 0.7); }
  .close { top: 18px; right: 18px; }
  .nav { top: 50%; transform: translateY(-50%); width: 48px; height: 48px; }
  .prev { left: 22px; }
  .next { right: 22px; }
  .count { position: fixed; bottom: 22px; left: 50%; transform: translateX(-50%); color: var(--muted); }
  @keyframes fade { from { opacity: 0; } }
</style>
