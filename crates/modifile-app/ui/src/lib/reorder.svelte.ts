// Dragging games into the order you want, on the side bar and the home page,
// the way apps are moved on a phone: the one you grab lifts and follows the
// pointer, the others slide out of its way, and on letting go it settles into
// the gap.
//
// Done with pointer events rather than the browser's drag and drop: the window
// takes file drops for .mfpack files, and on Windows that swallows the
// browser's own drag events inside the page. The browser's own dragging of
// images is switched off on these items for the same reason: it starts on the
// icon's picture and cancels the pointer events this relies on.
import { tick } from "svelte";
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

/// A list's items in drag order while it is being dragged, else as given.
export function ordered<T extends { id: string }>(group: string, items: T[]): T[] {
  if (drag.group !== group) return items;
  const byId = new Map(items.map((i) => [i.id, i]));
  return drag.order.map((id) => byId.get(id)).filter((i): i is T => !!i);
}

/// The picture of the item being carried, drawn over everything.
function makeGhost(node: HTMLElement, rect: DOMRect): HTMLElement {
  const ghost = node.cloneNode(true) as HTMLElement;
  ghost.removeAttribute("title");
  ghost.classList.remove("lifted");
  Object.assign(ghost.style, {
    position: "fixed",
    left: `${rect.left}px`,
    top: `${rect.top}px`,
    width: `${rect.width}px`,
    height: `${rect.height}px`,
    margin: "0",
    zIndex: "100",
    pointerEvents: "none",
    opacity: "1",
    transform: "scale(1.12)",
    filter: "drop-shadow(0 12px 22px rgba(0, 0, 0, 0.55))",
    transition: "transform 0.12s ease-out",
  });
  document.body.appendChild(ghost);
  return ghost;
}

/// `use:draggable={{ id, group, ids, axis }}` on each item of a list.
export function draggable(node: HTMLElement, initial: Options) {
  let opts = initial;
  node.dataset.dragGroup = opts.group;
  node.dataset.dragId = opts.id;

  let start: { x: number; y: number } | null = null;
  // Where in the item it was grabbed, so it stays under the pointer there.
  let grab = { x: 0, y: 0 };
  let ghost: HTMLElement | null = null;
  let pointer = -1;

  function down(e: PointerEvent) {
    if (e.button !== 0) return;
    start = { x: e.clientX, y: e.clientY };
    pointer = e.pointerId;
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", cancel);
  }

  function lift(e: PointerEvent) {
    const rect = node.getBoundingClientRect();
    grab = { x: e.clientX - rect.left, y: e.clientY - rect.top };
    ghost = makeGhost(node, rect);
    drag.group = opts.group;
    drag.id = opts.id;
    drag.order = opts.ids();
    document.body.classList.add("dragging-games");
    try {
      node.setPointerCapture(pointer);
    } catch {
      /* the window listeners still see the moves */
    }
  }

  function move(e: PointerEvent) {
    if (!start) return;
    if (!ghost) {
      // A click wobbles a little; only a real move picks it up.
      if (Math.hypot(e.clientX - start.x, e.clientY - start.y) < 5) return;
      lift(e);
    }
    e.preventDefault();
    ghost!.style.left = `${e.clientX - grab.x}px`;
    ghost!.style.top = `${e.clientY - grab.y}px`;

    // The ghost ignores the pointer, so this finds what is under it.
    const under = document
      .elementFromPoint(e.clientX, e.clientY)
      ?.closest<HTMLElement>(`[data-drag-group="${opts.group}"]`);
    const over = under?.dataset.dragId;
    if (!under || !over || over === opts.id) return;
    const r = under.getBoundingClientRect();
    const after = opts.axis === "y" ? e.clientY > r.top + r.height / 2 : e.clientX > r.left + r.width / 2;
    const rest = drag.order.filter((id) => id !== opts.id);
    rest.splice(rest.indexOf(over) + (after ? 1 : 0), 0, opts.id);
    if (rest.join("\n") !== drag.order.join("\n")) drag.order = rest;
  }

  function stopListening() {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", cancel);
    document.body.classList.remove("dragging-games");
    try {
      node.releasePointerCapture(pointer);
    } catch {
      /* not captured */
    }
    start = null;
  }

  /// Glide the ghost into the gap it leaves, then take it away.
  async function settle() {
    const g = ghost;
    ghost = null;
    if (!g) return;
    await tick();
    const slot = document.querySelector<HTMLElement>(
      `[data-drag-group="${opts.group}"][data-drag-id="${CSS.escape(opts.id)}"]`,
    );
    const to = slot?.getBoundingClientRect();
    if (to) {
      g.style.transition = "left 0.16s ease-out, top 0.16s ease-out, transform 0.16s ease-out";
      g.style.left = `${to.left}px`;
      g.style.top = `${to.top}px`;
      g.style.transform = "scale(1)";
      await new Promise((r) => setTimeout(r, 170));
    }
    g.remove();
  }

  function up() {
    const carried = !!ghost;
    stopListening();
    if (!carried) return;
    // The click that ends a drag is not a click on the game.
    const swallow = (e: Event) => {
      e.stopPropagation();
      e.preventDefault();
    };
    window.addEventListener("click", swallow, { capture: true, once: true });
    setTimeout(() => window.removeEventListener("click", swallow, { capture: true }), 0);
    const order = drag.order;
    save(order);
    // The gap stays faded until the ghost has landed in it.
    settle().then(() => {
      drag.group = "";
      drag.id = "";
      drag.order = [];
    });
  }

  function cancel() {
    stopListening();
    ghost?.remove();
    ghost = null;
    drag.group = "";
    drag.id = "";
    drag.order = [];
  }

  // The browser's own drag (of the icon's picture, or a link) would cancel
  // this one.
  const noNativeDrag = (e: DragEvent) => e.preventDefault();

  node.addEventListener("pointerdown", down);
  node.addEventListener("dragstart", noNativeDrag);
  return {
    update(next: Options) {
      opts = next;
      node.dataset.dragGroup = opts.group;
      node.dataset.dragId = opts.id;
    },
    destroy() {
      node.removeEventListener("pointerdown", down);
      node.removeEventListener("dragstart", noNativeDrag);
      stopListening();
      ghost?.remove();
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
