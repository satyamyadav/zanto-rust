export type Question = {
  title: string;
  body?: string;
  /** Names the act: "Delete 12 transactions", never "OK". */
  action: string;
  cancel?: string;
  /** Red button. */
  destructive?: boolean;
  /** The word the user must type first. */
  word?: string;
};

let pending = $state.raw<(Question & { answer: (yes: boolean) => void }) | null>(null);

export const question = {
  get pending() {
    return pending;
  },
};

export function confirm(q: Question): Promise<boolean> {
  answer(false);
  return new Promise((resolve) => (pending = { ...q, answer: resolve }));
}

export function answer(yes: boolean) {
  pending?.answer(yes);
  pending = null;
}
