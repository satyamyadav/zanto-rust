/** One line of the list of chats. */
export type Thread = { id: string; title: string };

const TITLES = [
  "Where did my money go in December?", "Sort my uncategorized payments", "Can I afford a new bike?", "Which subscriptions got more expensive?",
  "Food this year and last year", "Plan for the summer holiday", "What was unusual in November?", "How much did the car cost me?",
];

// shortcut: off, and with invented chats behind it, until package 2a has the real types. Connect it here.
export const assistant = $state({
  on: false,
  /** Newest first. */
  threads: Array.from({ length: 24 }, (_, i): Thread => ({ id: `chat-${i + 1}`, title: TITLES[i % TITLES.length] })),
  /** How many things are in the library. */
  saved: 0,
});
