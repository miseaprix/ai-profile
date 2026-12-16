import { $, connectButton, el, errorText, i18n, invoke, notice, run, start, t } from "./app.js";

const PROJECT = "https://github.com/miseaprix/ai-profile";
let state;
// Configurations whose numbers can be read.
let configs = [];
let drawn;
let drawnProfiles;

// ---- Tabs ----

const tabs = [...document.querySelectorAll("[role=tab]")];
function select(tab) {
  for (const x of tabs) {
    x.ariaSelected = String(x === tab);
    x.tabIndex = x === tab ? 0 : -1;
    $(`#${x.getAttribute("aria-controls")}`).hidden = x !== tab;
  }
}
tabs.forEach((tab, i) => {
  tab.onclick = () => select(tab);
  tab.onkeydown = (e) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
    if (!step) return;
    const next = tabs.at((i + step) % tabs.length);
    select(next);
    next.focus();
  };
});
select(tabs[0]);

// ---- Every change is saved at once ----

async function save(action) {
  notice();
  try {
    await action();
  } catch (e) {
    drawn = drawnProfiles = null;
    draw(state);
    notice(errorText(e));
  }
}
const saveSettings = (change) =>
  save(async () => {
    const settings = { ...state.settings, ...change };
    await invoke("set_settings", { settings, autostart: $("#autostart").checked });
    state.settings = settings;
  });

$("#autostart").onchange = () => saveSettings({});
$("#lang").onchange = (e) => saveSettings({ lang: e.target.value || null });
$("#terminal").onchange = (e) => saveSettings({ terminal: e.target.value || null });
$("#minutes").onchange = (e) => saveSettings({ usage_minutes: Number(e.target.value) });
$("#update-auto").onchange = (e) => saveSettings({ update_check: e.target.checked });
$("#menubar").onchange = (e) => {
  const [id, window] = e.target.value.split(" ");
  saveSettings({ menubar: id ? { id, window } : null });
};
$("#refresh").onclick = () => invoke("refresh_usage");
document.querySelectorAll("[data-page]").forEach((b) => (b.onclick = () => invoke("open_page", { url: PROJECT + b.dataset.page })));

$("#update-check").onclick = (e) =>
  run(e.target, async () => {
    const found = await invoke("check_update");
    $("#update-result").textContent = found ? t("update_available", { name: found[0].replace(/^v/, "") }) : t("update_none");
    $("#update-open").hidden = !found;
    $("#update-open").onclick = () => invoke("open_page", { url: found[1] });
  });

// ---- Notifications (macOS): what the system allows, and the one button that helps ----

async function drawNotifications() {
  const access = await invoke("notifications");
  $("#notify-group").hidden = access === "none";
  if (access === "none") return;
  $("#notify-status").textContent = t(`notifications_${access}`);
  const button = $("#notify-action");
  const [label, action] = {
    ask: ["notifications_ask_button", () => invoke("ask_notifications")],
    denied: ["notifications_settings_button", () => invoke("notification_settings")],
    allowed: ["notifications_test_button", () => invoke("test_notification")],
  }[access];
  button.textContent = t(label);
  // Redrawn after run(), which puts the old label back.
  button.onclick = () => run(button, action).then(drawNotifications);
}
// Allowed in System Settings while this window was elsewhere.
window.addEventListener("focus", () => drawNotifications());

// ---- Drawing ----

const fill = (id, list, value) => $(id).replaceChildren(...list.map(([v, text]) => el("option", { value: v, textContent: text, selected: v === value })));

function usageOf(p) {
  const on = el("input", { type: "checkbox", className: "switch", checked: p.usage, ariaLabel: t("show_usage", { name: p.name }) });
  const budget = el("input", { type: "number", min: "1", step: "any", value: p.budget_usd ?? "", ariaLabel: t("budget_for", { name: p.name }) });
  on.onchange = budget.onchange = () => save(() => invoke("set_usage", { id: p.id, usage: on.checked, budgetUsd: budget.valueAsNumber || null }));
  const problem = p.left?.problem;
  const status = p.usage && (problem ? t(`usage.${problem}`) : t("connected"));
  return el("div", { className: "group" },
    el("label", { className: "line" }, el("span", { textContent: p.name }, el("small", { textContent: t(p.kind) })), on),
    p.usage ? el("div", { className: "line" }, el("span", { className: "quiet", textContent: status }), problem === "login" ? connectButton(p) : null) : null,
    p.usage && p.kind === "gateway" ? el("label", { className: "line" }, el("span", { textContent: t("budget") }), budget) : null,
  );
}

function drawProfiles() {
  const shown = JSON.stringify([i18n.lang, configs.map((p) => [p.id, p.name, p.usage, p.budget_usd, p.left?.problem])]);
  if (shown === drawnProfiles || document.activeElement?.type === "number") return;
  drawnProfiles = shown;
  $("#profiles").replaceChildren(...configs.map(usageOf));
}
// A budget being typed is left alone until then.
$("#profiles").addEventListener("focusout", () => setTimeout(drawProfiles));

function draw(s) {
  state = s;
  configs = s.profiles.flatMap((p) => p.configs).filter((c) => c.harness === "claude" || c.kind === "gateway");
  const times = configs.flatMap((p) => p.left?.gauges.map((g) => g.at) ?? []);
  $("#last").textContent = times.length ? t("read_at", { when: new Intl.DateTimeFormat(i18n.lang, { hour: "2-digit", minute: "2-digit" }).format(Math.max(...times) * 1000) }) : "";
  // Readings arrive at any time: leave the controls alone unless something they show changed.
  drawProfiles();
  const shown = JSON.stringify([i18n.lang, s.settings, s.autostart, configs.map((p) => [p.id, p.name, p.usage])]);
  if (shown === drawn) return;
  drawn = shown;
  drawNotifications();
  $("#autostart").checked = s.autostart;
  $("#update-auto").checked = s.settings.update_check;
  fill("#lang", [["", t("system")], ...i18n.available], s.settings.lang ?? "");
  fill("#terminal", [["", t("system")], ...s.terminals.map((x) => [x, x])], s.settings.terminal ?? "");
  fill("#minutes", [1, 5, 15].map((n) => [String(n), t("minutes", { n })]), String(s.settings.usage_minutes));
  const { id, window } = s.settings.menubar ?? {};
  const choices = configs.filter((p) => p.usage).flatMap((p) => (p.kind === "gateway" ? ["month"] : ["5h", "7d"]).map((w) => [`${p.id} ${w}`, `${p.name}, ${t(`window_${w}`)}`]));
  fill("#menubar", [["", t("none")], ...choices], id ? `${id} ${window}` : "");
  document.querySelectorAll(".version").forEach((n) => (n.textContent = t("version", { version: i18n.version })));
}

start(draw);
