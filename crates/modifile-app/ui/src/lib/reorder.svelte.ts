// Dragging games into the order you want, on the side bar and the home page.
//
// Done with pointer events rather than the browser's drag and drop: the window
// takes file drops for .mfpack files, and on Windows that swallows the
// browser's own drag events inside the page.
import { api } from "./api";
import { ui, refreshGames, toast } from "./state.svelte";

/// The drag in progress. While it runs, the list being dragged in shows
/// `order` instead of its own, so things move out of the way as you go.
export const drag = $state({ group: "", id: "", order: [] as string[] });

interface Options {
  /// The game this element stands for.
  id: string;
  /// Which list it is in. Dragging only moves things within one list.
  group: string;
  /// The list's ids in the order shown, before the drag.
  ids: () => string[];
  /// A column (the side bar) compares heights; a grid compares widths.
  axis: "y" | "grid";
}

/// The ids of a list in drag order while it is being dragged, else as given.
export function ordered<T extends { id: string }>(group: string, items: T[]): T[] {
  if (drag.group !== group) return items;
  const byId = new Map(items.map((i) => [i.id, i]));
  return drag.order.map((id) => byId.get(id)).filter((i): i is T => !!i);
}

/// `use:draggable={{ id, group, ids, axis }}` on each item of a list.
export function draggable(node: HTMLElement, initial: Options) {
  let opts = initial;
  node.dataset.dragGroup = opts.group;
  node.dataset.dragId = opts.id;

  let start: { x: number; y: number } | null = null;
  let moving = false;

  function down(e: PointerEvent) {
    if (e.button !== 0) return;
    start = { x: e.clientX, y: e.clientY };
    moving = false;
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", cancel);
  }

  function move(e: PointerEvent) {
    if (!start) return;
    if (!moving) {
      // A click wobbles a little; only a real move starts dragging.
      if (Math.hypot(e.clientX - start.x, e.clientY - start.y) < 6) return;
      moving = true;
      drag.group = opts.group;
      drag.id = opts.id;
      drag.order = opts.ids();
      document.body.classList.add("dragging-games");
    }
    e.preventDefault();
    const under = document
      .elementFromPoint(e.clientX, e.clientY)
      ?.closest<HTMLElement>(`[data-drag-group="${opts.group}"]`);
    const over = under?.dataset.dragId;
    if (!under || !over || over === opts.id) return;
    const r = under.getBoundingClientRect();
    const after = opts.axis === "y" ? e.clientY > r.top + r.height / 2 : e.clientX > r.left + r.width / 2;
    const rest = drag.order.filter((id) => id !== opts.id);
    const at = rest.indexOf(over) + (after ? 1 : 0);
    rest.splice(at, 0, opts.id);
    if (rest.join("\n") !== drag.order.join("\n")) drag.order = rest;
  }

  function stopListening() {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", cancel);
    document.body.classList.remove("dragging-games");
    start = null;
  }

  function up() {
    const was = moving;
    stopListening();
    if (!was) return;
    // The click that ends a drag is not a click on the game.
    const swallow = (e: Event) => {
      e.stopPropagation();
      e.preventDefault();
    };
    window.addEventListener("click", swallow, { capture: true, once: true });
    setTimeout(() => window.removeEventListener("click", swallow, { capture: true }), 0);
    const order = drag.order;
    drag.group = "";
    drag.id = "";
    drag.order = [];
    save(order);
  }

  function cancel() {
    stopListening();
    drag.group = "";
    drag.id = "";
    drag.order = [];
  }

  node.addEventListener("pointerdown", down);
  return {
    update(next: Options) {
      opts = next;
      node.dataset.dragGroup = opts.group;
      node.dataset.dragId = opts.id;
    },
    destroy() {
      node.removeEventListener("pointerdown", down);
      stopListening();
    },
  };
}

/// Fit a reordered part of the list (the side bar shows only pinned games)
/// back into the whole: the same places, filled in the new order.
async function save(part: string[]) {
  const moved = new Set(part);
  let next = 0;
  const all = ui.games.map((g) => (moved.has(g.id) ? part[next++] : g.id));
  const byId = new Map(ui.games.map((g) => [g.id, g]));
  ui.games = all.map((id) => byId.get(id)!).filter(Boolean);
  try {
    await api.setGameOrder(all);
  } catch (e) {
    toast("error", `Could not save the order: ${e}`);
    refreshGames();
  }
}
