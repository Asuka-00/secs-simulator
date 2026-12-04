/**
 * Layout rules checked on the rendered page, so they hold for any screen, language and
 * window size: no per-widget expectations. Runs in the browser; returns one line per fault.
 */
export function auditLayout(): string[] {
  const out = new Set<string>();
  const vw = window.innerWidth;
  const rect = (el: Element) => el.getBoundingClientRect();
  const style = (el: Element) => getComputedStyle(el);

  const visible = (el: Element) => {
    // the canvas is pannable and zoomable: its content is not page layout
    if (el.closest(".vue-flow__viewport, [aria-hidden=true]:not(i):not(svg)")) return false;
    const r = rect(el);
    if (r.width < 1 || r.height < 1) return false;
    for (let a: Element | null = el; a; a = a.parentElement) {
      const s = style(a);
      if (s.display === "none" || s.visibility === "hidden" || s.opacity === "0") return false;
    }
    return true;
  };
  const name = (el: Element) => {
    const cls = [...el.classList].filter((c) => !c.startsWith("is-")).slice(0, 2).join(".");
    const parent = el.parentElement?.classList[0];
    const text = (el.textContent || el.getAttribute("placeholder") || "").trim().replace(/\s+/g, " ").slice(0, 30);
    return `${parent ? `.${parent} > ` : ""}${el.tagName.toLowerCase()}${cls ? `.${cls}` : ""} "${text}"`;
  };
  /** The part of an element not scrolled or clipped away, and whether `hidden` cut it. */
  const shown = (el: Element) => {
    const r = rect(el);
    let { left, right, top, bottom } = r;
    let cut = false;
    if (style(el).position !== "fixed") {
      for (let a = el.parentElement; a && a !== document.body; a = a.parentElement) {
        const s = style(a);
        const b = rect(a);
        if (s.overflowX !== "visible") {
          if (s.overflowX === "hidden" && (left < b.left - 1 || right > b.right + 1)) cut = true;
          left = Math.max(left, b.left);
          right = Math.min(right, b.right);
        }
        if (s.overflowY !== "visible") {
          if (s.overflowY === "hidden" && (top < b.top - 1 || bottom > b.bottom + 1)) cut = true;
          top = Math.max(top, b.top);
          bottom = Math.min(bottom, b.bottom);
        }
        if (s.position === "fixed") break;
      }
    }
    return { left, right, top, bottom, cut, empty: right - left < 1 || bottom - top < 1 };
  };
  const layer = (el: Element) => el.closest(".el-overlay, .el-popper, .el-message, .ui-menu") ?? document.body;
  // anything under a modal is not on screen as far as the user is concerned
  const modal = [...document.querySelectorAll(".el-overlay")].filter(visible).pop();
  const all = [...document.querySelectorAll("body *")].filter(
    (el) => visible(el) && (!modal || modal.contains(el) || !!el.closest(".el-popper, .el-message")),
  );

  // ---- controls: library widgets, buttons, and anything hand-made to look like one
  const boxed = (el: Element) => {
    const s = style(el);
    return (
      s.cursor === "pointer" &&
      ["Top", "Right", "Bottom", "Left"].every((side) => parseFloat(s[`border${side}Width` as "borderTopWidth"]) > 0)
    );
  };
  const kit = "button, .el-input__wrapper, .el-select__wrapper, .el-textarea__inner, .el-input-number";
  const controls = all.filter(
    (el) =>
      (el.matches(kit) || boxed(el)) &&
      !el.parentElement?.closest(`${kit}, .el-switch, .el-checkbox, .el-radio`) &&
      !el.closest(".el-checkbox, .el-radio, .el-switch, .vue-flow__controls") &&
      !shown(el).empty,
  );
  const marks = all.filter((el) => el.matches(".el-tag, .el-switch, .ui-status, .ui-tag") && !shown(el).empty);

  /** One toolbar or form row, not two panels that happen to touch. */
  const sameRow = (a: Element, b: Element) => {
    let common = a.parentElement;
    while (common && !common.contains(b)) common = common.parentElement;
    return !!common && rect(common).height <= 90;
  };
  /** Side by side on the same line: close horizontally, overlapping vertically. */
  const neighbours = (a: Element, b: Element) => {
    if (layer(a) !== layer(b) || a.contains(b) || b.contains(a) || !sameRow(a, b)) return false;
    const x = rect(a);
    const y = rect(b);
    const gap = Math.max(y.left - x.right, x.left - y.right);
    return gap >= -1 && gap <= 24 && Math.min(x.bottom, y.bottom) - Math.max(x.top, y.top) > 4;
  };

  controls.forEach((a, i) => {
    for (const b of controls.slice(i + 1)) {
      const x = rect(a);
      const y = rect(b);
      if (neighbours(a, b) && (Math.abs(x.top - y.top) > 1 || Math.abs(x.bottom - y.bottom) > 1)) {
        out.add(`not aligned: ${name(a)} (${Math.round(x.top)}–${Math.round(x.bottom)}) / ${name(b)} (${Math.round(y.top)}–${Math.round(y.bottom)})`);
      }
      if (layer(a) === layer(b) && !a.contains(b) && !b.contains(a)) {
        const p = shown(a);
        const q = shown(b);
        if (Math.min(p.right, q.right) - Math.max(p.left, q.left) > 1 && Math.min(p.bottom, q.bottom) - Math.max(p.top, q.top) > 1) {
          out.add(`overlap: ${name(a)} / ${name(b)}`);
        }
      }
    }
    for (const m of marks) {
      const x = rect(a);
      const y = rect(m);
      if (neighbours(a, m) && Math.abs(x.top + x.bottom - (y.top + y.bottom)) > 4) {
        out.add(`off centre: ${name(m)} beside ${name(a)}`);
      }
    }
    if (a.matches(".el-button")) {
      // the library's own margin stacking on a row's gap makes one space wider than the rest
      const parent = a.parentElement!;
      if (parseFloat(style(a).marginLeft) > 0 && parseFloat(style(parent).columnGap) > 0) {
        out.add(`extra margin on top of the gap: ${name(a)}`);
      }
      for (const b of controls) {
        const space = rect(b).left - rect(a).right;
        if (b !== a && b.matches(".el-button") && neighbours(a, b) && rect(b).left > rect(a).left && space < 4) {
          out.add(`buttons touch: ${name(a)} / ${name(b)}`);
        }
      }
    }
    if (shown(a).cut) out.add(`cut off by its container: ${name(a)}`);
    if (a.matches("button") && a.scrollWidth > a.clientWidth + 1) out.add(`content wider than button: ${name(a)}`);
  });

  // ---- text
  const lines = (el: Element) => {
    const centres: number[] = [];
    const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      if (!n.textContent?.trim()) continue;
      const range = document.createRange();
      range.selectNodeContents(n);
      for (const r of range.getClientRects()) {
        const c = (r.top + r.bottom) / 2;
        if (!centres.some((v) => Math.abs(v - c) < 8)) centres.push(c);
      }
    }
    return centres.length;
  };
  const oneLine = "button, .el-tag, .ui-status, .el-select__wrapper, .el-switch__label, .el-radio-button, .el-checkbox, .el-dropdown-menu__item, .ui-menu li";
  for (const el of all) {
    if (el.matches(oneLine) && lines(el) > 1) out.add(`wraps: ${name(el)}`);

    const ownText = [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent?.trim());
    const s = style(el);
    if (ownText && !el.closest("pre, textarea, .el-textarea")) {
      if (el.clientWidth > 0 && el.scrollWidth > el.clientWidth + 1) {
        if (s.overflowX === "visible") out.add(`text spills out: ${name(el)}`);
        // an ellipsis is fine only where the full text is one hover away
        else if (s.overflowX === "hidden" && !(s.textOverflow === "ellipsis" && el.closest("[title]"))) {
          out.add(`text cut off: ${name(el)}`);
        }
      }
      const p = shown(el);
      if (!p.empty && (rect(el).right > vw + 1 || rect(el).left < -1) && p.right >= vw - 1) {
        out.add(`outside the window: ${name(el)}`);
      }
    }
    // a sideways scrollbar means something does not fit; logs and code are meant to scroll
    if (/(auto|scroll)/.test(s.overflowX) && el.scrollWidth > el.clientWidth + 1) {
      if (!el.matches("pre, textarea, input") && !el.closest(".log-list, .el-input")) {
        out.add(`needs sideways scrolling (${el.scrollWidth - el.clientWidth}px): ${name(el)}`);
      }
    }
    if (el instanceof HTMLInputElement && el.placeholder && !el.value) {
      const ctx = document.createElement("canvas").getContext("2d")!;
      ctx.font = `${s.fontSize} ${s.fontFamily}`;
      if (ctx.measureText(el.placeholder).width > el.clientWidth + 1) out.add(`placeholder does not fit: ${name(el)}`);
    }
  }
  if (document.documentElement.scrollWidth > vw) out.add("the page scrolls sideways");
  return [...out].sort();
}
