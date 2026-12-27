// Density scales the whole layout (`app.css`). Light and dark: `mode-watcher`.

export type Density = "compact" | "normal" | "relaxed";

const DENSITY_KEY = "zanto-density";

export const density = $state({ value: "normal" as Density });

export function bootstrapDensity() {
  const stored = localStorage.getItem(DENSITY_KEY);
  density.value =
    stored === "compact" || stored === "normal" || stored === "relaxed" ? stored : "normal";
  document.documentElement.dataset.density = density.value;
}

export function setDensity(value: Density) {
  density.value = value;
  localStorage.setItem(DENSITY_KEY, value);
  document.documentElement.dataset.density = value;
}
