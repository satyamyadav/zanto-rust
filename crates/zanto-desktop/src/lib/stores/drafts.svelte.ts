// What was typed into a form stays until it is saved or cancelled, also when the page
// changes. Never for passwords.

export class Draft<T extends object> {
  value = $state() as T;
  #from = $state("");

  constructor(from: T) {
    this.reset(from);
  }
  /** Something was typed. */
  get changed() {
    return JSON.stringify(this.value) !== this.#from;
  }
  /** The saved record is not the one this form began with. */
  isOld(saved: T) {
    return JSON.stringify(saved) !== this.#from;
  }
  reset(from: T) {
    this.#from = JSON.stringify(from);
    this.value = JSON.parse(this.#from);
  }
}

const drafts = new Map<string, Draft<any>>();

/** The form `key`, for example "account:3" or "transaction:new". `from` is what is saved.
 * Call it each time the form opens: after `clearDraft` the old one still has its text. */
export function draft<T extends object>(key: string, from: T): Draft<T> {
  const old = drafts.get(key);
  if (old?.changed) return old;
  const fresh = new Draft(from);
  drafts.set(key, fresh);
  return fresh;
}

/** After saving or cancelling. */
export function clearDraft(key: string) {
  drafts.delete(key);
}
