/** Longer than a double click. */
const PAUSE = 500;

/** For a list whose rows go away after an answer (`use:steady`). The next row moves under the mouse, so
 * for a moment the mouse does nothing: the second half of a double click would answer it unseen. The
 * focus goes to the row that is now in this place, or to the heading if none is left. */
export function steady(list: HTMLElement) {
  const area = list.closest("[data-area], [role=dialog]")!;
  const title = area.querySelector<HTMLElement>("h1, h2, [data-dialog-title]");
  const heading = list.closest("section")?.querySelector<HTMLElement>("h2, h3") ?? title;
  // The row the user was in last. Its menu and its question are elsewhere in the page.
  let used: Element | null = null;
  let at = 0;
  function use(e: Event) {
    const target = e.target as Element;
    const over = target.closest?.("[role=dialog], [role=menu]");
    if (over && over !== area) return;
    at = [...list.children].findIndex((row) => row.contains(target));
    used = list.children[at] ?? null;
  }

  function gone() {
    used = null;
    // Not the area itself: it still scrolls.
    const content = area.firstElementChild as HTMLElement;
    content.style.pointerEvents = "none";
    setTimeout(() => {
      content.style.pointerEvents = "";
      // The second click took it away again.
      focus();
    }, PAUSE);
    setTimeout(focus, 50);
  }
  function focus() {
    const now = document.activeElement;
    const over = now?.closest("[role=dialog], [role=menu]");
    // What is still closing gives the focus back first.
    if (over && over !== area) return void setTimeout(focus, 50);
    if (now && now !== document.body) return;
    const row = list.isConnected ? list.children[Math.min(at, list.children.length - 1)] : undefined;
    const next = (row ?? (heading?.isConnected ? heading : title)) as HTMLElement | null;
    if (!next) return;
    next.tabIndex = -1;
    next.focus({ preventScroll: true });
  }

  addEventListener("focusin", use, true);
  addEventListener("click", use, true);
  const seen = new MutationObserver(() => {
    if (used && !used.isConnected) gone();
  });
  seen.observe(list, { childList: true });
  return {
    destroy() {
      removeEventListener("focusin", use, true);
      removeEventListener("click", use, true);
      seen.disconnect();
      // The last row took the list with it. Without the title it is another page.
      queueMicrotask(() => {
        if (used && !list.isConnected && title?.isConnected) gone();
      });
    },
  };
}
