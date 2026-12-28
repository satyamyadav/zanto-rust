// The list of chats in the menu.
import { SvelteSet } from "svelte/reactivity";
import { ipc, type ChatInfo } from "$lib/ipc";

export const PAGE = 30;

class Chats {
  list = $state.raw<ChatInfo[]>([]);
  /** Found with this search, archived or not. */
  total = $state(0);
  search = $state("");
  archived = $state(false);
  limit = $state(PAGE);
  /** How many there are without a search: the search field comes from 10 on. */
  all = $state(0);
  /** Answered while another page was open. */
  unseen = new SvelteSet<string>();
  #newest = 0;

  constructor() {
    void this.reload();
    void ipc.onDataChanged((areas) => {
      if (areas.includes("chats")) void this.reload();
    });
  }
  async reload() {
    const mine = ++this.#newest;
    const { search, archived, limit } = this;
    try {
      const found = await ipc.listChats({ archived, search: search || undefined, offset: 0, limit });
      if (mine !== this.#newest) return;
      this.list = found.chats;
      this.total = found.total;
      if (!search && !archived) this.all = found.total;
    } catch (e) {
      console.error(e);
    }
  }
  show(set: { search?: string; archived?: boolean; limit?: number }) {
    Object.assign(this, set);
    void this.reload();
  }
}

export const chats = new Chats();
