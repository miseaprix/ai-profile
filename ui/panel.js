import { $, actionsOf, el, gaugesOf, iconOf, invoke, notice, orcaButton, start, stateOf, t } from "./app.js";

const launch = async (p) => {
  // A first sign-in needs the guide, which lives in the window.
  if (p.first_run) return invoke("show_window", { login: p.id });
  await invoke("open_desktop", { id: p.id });
  await invoke("close_panel");
};

// What Orca changes, or what is left to set, is explained in the window.
const openOrca = async (profile) => {
  if (!profile.orca_opened) return invoke("show_window");
  const codex = await invoke("open_orca", { id: profile.id });
  if (codex === "missing") return notice(t("orca_codex_missing"));
  await invoke(codex === "ready" ? "close_panel" : "show_window");
};

$("#open").onclick = () => invoke("show_window");
addEventListener("keydown", (e) => e.key === "Escape" && invoke("close_panel"));
new ResizeObserver(() => invoke("panel_height", { height: Math.ceil($("#panel").getBoundingClientRect().height) })).observe($("#panel"));

function row(p) {
  const node = el("article", { className: "row" }, iconOf(p), el("div", { className: "who" }, el("h3", { textContent: p.name, title: p.name }), stateOf(p)), ...actionsOf(p, launch, true), gaugesOf(p, true));
  node.dataset.color = p.color;
  node.classList.toggle("running", p.running);
  return node;
}

start(({ profiles }) => {
  $("#profiles").replaceChildren(
    ...profiles.filter((x) => x.configs.length).map((x) =>
      el("section", {}, el("header", {}, el("h2", { textContent: x.name, title: x.name }), orcaButton(x, openOrca)), ...x.configs.map(row)),
    ),
  );
});
