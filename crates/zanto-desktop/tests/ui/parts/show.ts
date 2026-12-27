import { mount } from "svelte";
import "../../../src/app.css";
import Parts from "./Parts.svelte";

export function show() {
  mount(Parts, { target: document.body });
}
