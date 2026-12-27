import { ipc, type Area } from "$lib/ipc";

/** Data for a page: loaded now, when something `load` reads changes, and when Rust says
 * that one of the `areas` changed. The last data stays until the new one is there, also
 * when `load` asks for something else: put a form for one record into `{#key id}`. */
export function live<T>(load: () => Promise<T>, ...areas: Area[]) {
  let data = $state.raw<T>();
  let error = $state<string | null>(null);
  let newest = 0;

  async function reload() {
    const mine = ++newest;
    try {
      const answer = await load();
      if (mine === newest) [data, error] = [answer, null];
    } catch (e) {
      if (mine === newest) error = String(e);
    }
  }
  $effect(() => void reload());
  $effect(() => {
    const off = ipc.onDataChanged((changed) => {
      if (changed.some((area) => areas.includes(area))) reload();
    });
    return () => void off.then((stop) => stop());
  });

  return {
    get data() {
      return data;
    },
    get error() {
      return error;
    },
    reload,
  };
}
