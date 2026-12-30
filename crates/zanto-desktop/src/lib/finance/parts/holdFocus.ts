/** For a card with a button that goes away once its sheet has saved (`use:holdFocus`). The focus
 * would be lost with it, so it goes to the menu of the card, or to the card if it has none. */
export function holdFocus(card: HTMLElement) {
  let used: Element | null = null;
  const use = (e: Event) => void (used = e.target as Element);
  function focus() {
    const now = document.activeElement;
    // The sheet may still be closing.
    if (now?.closest("[role=dialog]")) return void setTimeout(focus, 50);
    if ((now && now !== document.body) || !card.isConnected) return;
    const menu = card.querySelector<HTMLElement>('[aria-haspopup="menu"]');
    if (!menu) card.tabIndex = -1;
    (menu ?? card).focus({ preventScroll: true });
  }
  card.addEventListener("focusin", use);
  card.addEventListener("click", use);
  const seen = new MutationObserver(() => {
    if (!used || used.isConnected) return;
    used = null;
    setTimeout(focus, 50);
  });
  seen.observe(card, { childList: true, subtree: true });
  return { destroy: () => seen.disconnect() };
}
