/** The path of another file in the same folder. */
export const besides = (path: string, name: string) => path.replace(/[^/\\]*$/, name);
