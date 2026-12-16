// Shared by the window and the menu bar panel.
const { core, event } = window.__TAURI__;
export const invoke = core.invoke;
export const $ = (s, root = document) => root.querySelector(s);

export let i18n = { strings: {}, available: [] };
export const t = (key, values = {}) =>
  (i18n.strings[key] ?? key).replace(/\{(\w+)\}/g, (_, k) => values[k] ?? "");
export const errorText = (e) => (e?.code ? t(`error.${e.code}`, { detail: e.detail }) : String(e));

export function el(tag, props = {}, ...children) {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children.filter((c) => c != null));
  return node;
}

export function notice(text, action) {
  const box = $("#notice");
  box.replaceChildren(text ?? "", ...(action ? [action] : []));
  box.hidden = !text;
}

// **text** in a translation is shown in bold. Built from text nodes: never parsed as HTML.
const rich = (text) => text.split("**").map((part, i) => (i % 2 ? el("strong", { textContent: part }) : part));

async function translate() {
  i18n = await invoke("i18n");
  document.documentElement.lang = i18n.lang;
  document.querySelectorAll("[data-t]").forEach((n) => n.replaceChildren(...rich(t(n.dataset.t))));
}

export function iconOf(p) {
  if (p.icon) return el("img", { src: p.icon, alt: "", className: "icon" });
  const initial = el("span", { className: "icon initial", textContent: [...p.name][0] });
  initial.ariaHidden = "true";
  return initial;
}

export function stateOf(p) {
  const text = !p.desktop_dir ? t("terminal_only") : t(p.running ? "open" : "stopped");
  return el("span", { className: "state", textContent: text });
}

// ---- What is left ----

const number = (n, options) => new Intl.NumberFormat(i18n.lang, options).format(n);
const percent = (n) => t("percent", { name: number(Math.round(n)) });
const dollars = (n) => number(n, { style: "currency", currency: "USD", currencyDisplay: "narrowSymbol", maximumFractionDigits: n % 1 ? 2 : 0 });
function when(seconds) {
  const d = new Date(seconds * 1000);
  const today = d.toDateString() === new Date().toDateString();
  return new Intl.DateTimeFormat(i18n.lang, { ...(today ? {} : { weekday: "short", day: "numeric" }), hour: "2-digit", minute: "2-digit" }).format(d);
}

function gauge(g, compact) {
  const name = t(`window_${g.window}`);
  if (g.state === "unavailable") return el("div", { className: "gauge old" }, el("p", {}, el("span", { textContent: name }), el("span", { textContent: t("unavailable") })));
  const known = g.remaining_pct != null;
  const value = !known ? t("spent_usd", { spent: dollars(g.used_usd) })
    : g.limit_usd ? t("left_usd", { left: dollars(g.remaining_usd), limit: dollars(g.limit_usd) })
    : t("left", { pct: percent(g.remaining_pct) });
  const pace = Math.round(g.pace ?? 0);
  const level = !known ? "" : g.remaining_pct < 10 ? "low" : pace < 0 ? "behind" : "ahead";
  const node = el("div", { className: `gauge ${g.state === "stale" ? "old" : level}` }, el("p", {}, el("span", { textContent: name }), el("strong", { textContent: value })));
  if (known) {
    const fill = el("i");
    fill.style.inlineSize = `${g.remaining_pct}%`;
    const bar = el("div", { className: "bar", role: "meter", ariaLabel: name, ariaValueMin: "0", ariaValueMax: "100", ariaValueNow: String(Math.round(g.remaining_pct)), ariaValueText: value }, fill);
    node.append(bar);
  }
  const paceText = g.pace == null ? "" : pace ? t(pace > 0 ? "pace_ahead" : "pace_behind", { pct: percent(Math.abs(pace)) }) : t("pace_even");
  const notes = g.state === "stale" ? [t("read_at", { when: when(g.at) })] : [paceText, g.resets_at && t("resets", { when: when(g.resets_at) })];
  if (compact && g.state !== "stale") node.title = notes.filter(Boolean).join(", ");
  else node.append(el("small", {}, ...notes.filter(Boolean).map((x) => el("span", { textContent: x }))));
  return node;
}

export function connectButton(p) {
  const b = el("button", { textContent: t("connect_claude"), title: t("connect_help") });
  b.onclick = () => run(b, () => invoke("login_claude", { id: p.id }));
  return b;
}

// Gauges of a profile, or why there are none. Nothing when turned off.
export function gaugesOf(p, compact) {
  if (!p.left) return null;
  const { gauges, problem } = p.left;
  const box = el("div", { className: "gauges" }, ...gauges.map((g) => gauge(g, compact)));
  if (problem === "login") box.append(connectButton(p));
  else if (problem && (problem !== "loading" || !gauges.length) && !gauges.some((g) => g.state === "fresh")) box.append(el("small", { textContent: problem === "loading" ? t("usage.loading") : `${t("unavailable")}. ${t(`usage.${problem}`)}` }));
  return box;
}

// Terminal and Claude Desktop buttons. `launch` lets the window guide a first sign-in.
export function actionsOf(p, launch, compact) {
  const terminal = el("button", { className: p.desktop_dir ? "" : "primary", textContent: t("terminal"), title: t("terminal_for", { name: p.name }) });
  terminal.onclick = () => run(terminal, () => invoke("open_terminal", { id: p.id }));
  if (!p.desktop_dir) return [terminal];
  const main = el("button", { className: p.running ? "" : "primary", textContent: !p.running ? "Claude" : t(compact ? "show" : "show_claude"), title: t("desktop_for", { name: p.name }) });
  main.ariaLabel = `${main.textContent} : ${p.name}`;
  main.onclick = () => run(main, () => launch(p), t("launching"));
  return [terminal, main];
}

// One Orca per profile. Null when Orca is not installed.
export function orcaButton(profile, open) {
  if (!profile.orca) return null;
  const b = el("button", { className: "orca", title: t("orca_for", { name: profile.name }) }, profile.orca_icon && el("img", { src: profile.orca_icon, alt: "" }), "Orca");
  b.onclick = () => run(b, () => open(profile));
  return b;
}

export async function run(button, action, busy) {
  const content = [...button.childNodes];
  button.disabled = true;
  if (busy) button.textContent = busy;
  notice();
  try {
    await action();
  } catch (e) {
    notice(errorText(e));
  } finally {
    button.disabled = false;
    button.replaceChildren(...content);
  }
}

// Draws again on every change, and keeps the keyboard focus where it was.
export async function start(draw) {
  const refresh = async () => {
    try {
      await translate();
      const state = await invoke("state");
      const buttons = () => [...document.querySelectorAll("#profiles button")];
      const focused = buttons().indexOf(document.activeElement);
      draw(state);
      if (focused >= 0) buttons()[focused]?.focus();
    } catch (e) {
      notice(errorText(e));
    }
  };
  await event.listen("changed", refresh);
  await refresh();
}
