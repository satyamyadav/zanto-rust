import { day } from "$lib/format";

/** "2026-12-27 14:05": "27 Dec 2026, 14:05". Two copies of one day must look different. */
export const time = (date: string) => [day(date), date.slice(11)].filter(Boolean).join(", ");

/** The path of another file in the same folder. */
export const besides = (path: string, name: string) => path.replace(/[^/\\]*$/, name);
