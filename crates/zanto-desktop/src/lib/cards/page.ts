// A page made by the assistant is hostile. It is shown without scripts: cleaned here, in a
// frame with `sandbox=""`, and with a content policy of its own. See spec 01, section 6.2.

const GONE = "script, link, meta, base, iframe, frame, frameset, object, embed, form, noscript, template, portal, animate, animateMotion, animateTransform, set";
/** Attributes that lead somewhere or load something. */
const ADDRESS = ["href", "xlink:href", "action", "formaction", "ping", "srcset", "srcdoc", "target"];
const LOADED = ["src", "poster", "background", "data"];
const POLICY = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:; form-action 'none'; base-uri 'none'";

/** The text for `srcdoc`. */
export function cleanPage(html: string): string {
  // Parsing alone runs and loads nothing.
  const doc = new DOMParser().parseFromString(html, "text/html");
  doc.querySelectorAll(GONE).forEach((e) => e.remove());
  for (const element of doc.querySelectorAll("*")) {
    for (const { name, value } of [...element.attributes]) {
      const low = name.toLowerCase();
      const remove = low.startsWith("on") || ADDRESS.includes(low) || (LOADED.includes(low) && !value.trim().startsWith("data:"));
      if (remove) element.removeAttribute(name);
    }
  }
  const styles = [...doc.head.querySelectorAll("style")].map((s) => s.outerHTML).join("");
  return `<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${POLICY}">${styles}${doc.body.outerHTML}`;
}
