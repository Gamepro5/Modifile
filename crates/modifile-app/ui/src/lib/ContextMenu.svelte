<script lang="ts">
  // The app's own right-click menu, drawn where the click was and kept on
  // screen. Pages fill it through `contextMenu()` in state.svelte.ts.
  import { ui, closeMenu } from "./state.svelte";
  import Icon from "./Icon.svelte";

  let box = $state<HTMLDivElement | null>(null);
  let pos = $state({ x: 0, y: 0 });

  // Nudge the menu back inside the window when it would spill off an edge.
  $effect(() => {
    const m = ui.menu;
    if (!m || !box) return;
    const r = box.getBoundingClientRect();
    pos = {
      x: Math.max(6, Math.min(m.x, window.innerWidth - r.width - 6)),
      y: Math.max(6, Math.min(m.y, window.innerHeight - r.height - 6)),
    };
  });

  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape") closeMenu();
  }
</script>

<svelte:window onkeydown={onKey} onblur={closeMenu} onresize={closeMenu} />

{#if ui.menu}
  <!-- A click anywhere outside the menu closes it. -->
  <div class="backdrop" role="presentation" onmousedown={closeMenu} oncontextmenu={(e) => { e.preventDefault(); closeMenu(); }}></div>
  <div class="menu" role="menu" bind:this={box} style:left="{pos.x || ui.menu.x}px" style:top="{pos.y || ui.menu.y}px">
    {#each ui.menu.items as item}
      {#if item}
        <button class="item" class:danger={item.danger} role="menuitem" disabled={item.disabled}
          onclick={() => { closeMenu(); item.run(); }}>
          <span class="ic">{#if item.icon}<Icon name={item.icon} size={16} />{/if}</span>
          {item.label}
        </button>
      {:else}
        <hr />
      {/if}
    {/each}
  </div>
{/if}

<style>
  .backdrop { position: fixed; inset: 0; z-index: 90; }
  .menu {
    position: fixed; z-index: 91; min-width: 230px; padding: 6px;
    display: flex; flex-direction: column;
    background: var(--raised); border: 1px solid var(--line-strong); border-radius: 10px;
    box-shadow: 0 12px 34px rgba(0, 0, 0, 0.45);
  }
  .item {
    display: flex; align-items: center; gap: 10px; justify-content: flex-start;
    height: auto; padding: 8px 10px; border: none; background: none; border-radius: 6px;
    text-align: left; font-size: 15px;
  }
  .item:hover:not(:disabled) { background: var(--card); }
  .item.danger { color: var(--bad); }
  .ic { width: 16px; display: inline-flex; }
  hr { border: none; border-top: 1px solid var(--line); margin: 5px 4px; }
</style>
