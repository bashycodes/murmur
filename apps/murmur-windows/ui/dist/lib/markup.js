// Template builders for the design's settings layout (fl-group / fl-row).
// Static markup only: every argument is the page's own text or markup,
// never user data.
/** `<div class="fl-row">`: title + optional description on the left, `control` on the right. */
export function row(title, desc, control, attrs = "") {
    const d = desc ? `<div class="fl-row-desc">${desc}</div>` : "";
    return `<div class="fl-row"${attrs ? ` ${attrs}` : ""}><div class="fl-row-text"><div class="fl-row-title">${title}</div>${d}</div><div class="fl-row-control">${control}</div></div>`;
}
/** A titled group of rows. */
export function group(title, rows, attrs = "") {
    const t = title ? `<h3 class="fl-group-title">${title}</h3>` : "";
    return `<section class="lw-section"${attrs ? ` ${attrs}` : ""}>${t}<div class="fl-group">${rows}</div></section>`;
}
/** A group titled "Advanced", closed until the user opens it (a `<details>`
 *  fold; Speech to text, AI cleanup and Your server). `attrs` go on the fold. */
export function advanced(rows, attrs = "") {
    return `<details class="lw-section lw-fold"${attrs ? ` ${attrs}` : ""}><summary class="fl-group-title">Advanced</summary><div class="fl-group">${rows}</div></details>`;
}
/** A switch bound to a checkbox `id` (page logic reads `.checked`). */
export function toggle(id, label, attrs = "") {
    return `<input type="checkbox" role="switch" class="fl-toggle" id="${id}" aria-label="${label}"${attrs ? ` ${attrs}` : ""} />`;
}
/** The settings page heading + optional intro. */
export function heading(title, intro = "") {
    return `<h2 class="fl-modal-title${intro ? " has-intro" : ""}">${title}</h2>${intro ? `<p class="lw-intro">${intro}</p>` : ""}`;
}
/** A `<select>` saved to prefs; `options` are [value, label] pairs. */
export function select(id, options, cls = "lw-w160") {
    return `<select id="${id}" class="fl-select ${cls}" data-save="prefs">${options
        .map(([v, l]) => `<option value="${v}">${l}</option>`)
        .join("")}</select>`;
}
