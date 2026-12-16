import { $, actionsOf, el, errorText, gaugesOf, iconOf, invoke, notice, orcaButton, run, start, stateOf, t } from "./app.js";

const COLORS = ["orange", "red", "amber", "green", "cyan", "blue", "violet", "pink"];
let state;
let importOffered = false;
const configs = () => state.profiles.flatMap((p) => p.configs);
const profileOf = (c) => state.profiles.find((p) => p.id === c.profile);

// ---- Dialogs ----

// Opens a dialog; `submit` runs on confirmation and keeps it open on error.
function ask(id, submit, onClose) {
  const dialog = $(id);
  const form = $("form", dialog);
  const error = $(".error", dialog);
  const ok = $("footer button:last-child", dialog);
  error.textContent = "";
  ok.disabled = false;
  form.onsubmit = async (e) => {
    e.preventDefault();
    ok.disabled = true;
    error.textContent = "";
    try {
      await submit(form.elements);
      dialog.close("ok");
    } catch (err) {
      error.textContent = errorText(err);
    } finally {
      ok.disabled = false;
    }
  };
  $(".cancel", dialog).onclick = () => dialog.close("");
  dialog.onclose = () => onClose?.(dialog.returnValue === "ok");
  dialog.returnValue = "";
  dialog.showModal();
  return form.elements;
}

const hasExtraDesktop = () => configs().some((c) => c.id !== "default" && c.desktop_dir);
const saveSettings = (change, autostart = state.autostart) => invoke("set_settings", { settings: { ...state.settings, ...change }, autostart });

// The badge is drawn here, so that any image, letter or emoji becomes one small PNG.
async function badgePng(f) {
  const size = 256;
  const canvas = el("canvas", { width: size, height: size });
  const c = canvas.getContext("2d");
  const file = f.badge_image.files[0];
  const text = f.badge_text.value.trim();
  if (file) {
    const img = new Image();
    img.src = URL.createObjectURL(file);
    try {
      await img.decode();
    } catch {
      throw { code: "icon_failed", detail: file.name };
    } finally {
      URL.revokeObjectURL(img.src);
    }
    const [w, h] = [img.naturalWidth || size, img.naturalHeight || size];
    const k = size / Math.max(w, h);
    c.drawImage(img, (size - w * k) / 2, (size - h * k) / 2, w * k, h * k);
  } else {
    const first = [...new Intl.Segmenter().segment(text || f.name.value.trim() || "?")][0].segment;
    c.font = "700 210px 'Space Grotesk', 'Apple Color Emoji'";
    c.textAlign = "center";
    c.textBaseline = "alphabetic";
    c.fillStyle = "#0d1426";
    const m = c.measureText(first.toUpperCase());
    c.fillText(first.toUpperCase(), size / 2, size / 2 + (m.actualBoundingBoxAscent - m.actualBoundingBoxDescent) / 2, size);
  }
  const blob = await new Promise((r) => canvas.toBlob(r, "image/png"));
  return [...new Uint8Array(await blob.arrayBuffer())];
}

const iconChoice = async (f) => ({ color: f.color.value, badge: f.style.value === "badge" ? await badgePng(f) : null });

// Suggestions only: any model can be typed. `source` gives the address and key, or null.
function suggestModels(dialog, source) {
  const help = $(".models", dialog);
  $("#models").replaceChildren();
  help.textContent = t("model_help");
  let turn = 0;
  let asked;
  return async () => {
    const from = source();
    const key = JSON.stringify(from);
    if (key === asked) return;
    asked = key;
    const mine = ++turn;
    $("#models").replaceChildren();
    help.textContent = t("model_help");
    if (!from) return;
    try {
      const models = await invoke("gateway_models", from);
      if (mine !== turn) return;
      $("#models").replaceChildren(...models.map((value) => el("option", { value })));
      help.textContent = t("model_found", { n: models.length });
    } catch (e) {
      if (mine === turn) help.textContent = errorText(e);
    }
  };
}

function freeName(profile, harness) {
  const taken = configs().map((c) => c.name.toLowerCase());
  const base = profile.id === "default" ? "" : harness === "codex" ? `${profile.name} Codex` : profile.name;
  return taken.includes(base.toLowerCase()) ? "" : base;
}

// Creation in a profile, or icon change of an existing configuration.
function configDialog(profile, config) {
  const dialog = $("#d-config");
  const form = $("form", dialog);
  form.reset();
  $("h2", dialog).textContent = config ? `${t("change_icon")} : ${config.name}` : t("config_title", { name: profile.name });
  $(".ok", dialog).textContent = t(config ? "save" : "create");
  $("#colors").replaceChildren(
    ...COLORS.map((color) => {
      const label = el("label", { title: t(`color_${color}`) }, el("input", { type: "radio", name: "color", value: color, ariaLabel: t(`color_${color}`) }));
      label.dataset.color = color;
      return label;
    }),
  );
  const f = form.elements;
  f.color.value = config?.color ?? COLORS.filter((c) => !configs().some((p) => p.color === c))[0] ?? "violet";
  if (config) {
    f.harness.value = config.harness;
    f.style.value = config.icon_style;
  }
  f.name.value = config ? config.name : freeName(profile, "claude");
  let named = false;
  f.name.oninput = () => (named = true);

  f.secret.replaceChildren(
    ...profile.secrets.map((x) => el("option", { value: x.id, textContent: x.name })),
    el("option", { value: "", textContent: t("key_add") }),
  );
  f.url.value = profile.configs.find((c) => c.base_url)?.base_url ?? "";
  const secret = () => (f.secret.value ? { existing: f.secret.value } : { new: { name: f.key_name.value.trim() || profile.name, key: f.token.value.trim() } });
  const models = suggestModels(dialog, () => (f.url.value.trim() && (f.secret.value || f.token.value.trim()) ? { profile: profile.id, baseUrl: f.url.value.trim(), secret: secret() } : null));

  f.copy_from.replaceChildren(
    el("option", { value: "", textContent: t("copy_none") }),
    ...configs().filter((c) => c.harness === "claude").map((c) => el("option", { value: c.id, textContent: c.name })),
  );
  let folder = null;
  const showFolder = () => {
    $("#folder").textContent = folder ?? t("folder_default", { profile: profile.id });
    $("#folder-clear").hidden = !folder;
  };
  $("#folder-pick").onclick = async () => {
    folder = (await invoke("pick_folder", { title: t("config_dir") })) ?? folder;
    showFolder();
  };
  $("#folder-clear").onclick = () => {
    folder = null;
    showFolder();
  };
  showFolder();

  let turn = 0;
  const update = async () => {
    const claude = f.harness.value === "claude";
    const gateway = !config && f.kind.value === "gateway";
    const drawn = claude && state.claude_installed;
    if (!config && !named) f.name.value = freeName(profile, f.harness.value);
    for (const n of dialog.querySelectorAll(".f-claude")) n.hidden = !claude;
    for (const n of dialog.querySelectorAll(".f-new")) n.hidden = !!config || (n.classList.contains("f-claude") && !claude);
    $(".f-auto", dialog).hidden = !!config || !claude || !state.claude_installed || hasExtraDesktop() || state.autostart;
    $(".f-gw", dialog).hidden = !gateway;
    $(".f-secret", dialog).hidden = !profile.secrets.length;
    for (const n of dialog.querySelectorAll(".f-token")) n.hidden = !!f.secret.value;
    f.url.required = gateway;
    f.token.required = gateway && !f.secret.value;
    // Codex's own default model is rarely one a gateway offers.
    f.model.required = gateway && !claude;
    $("#preview").hidden = $(".f-style", dialog).hidden = !drawn;
    $("#badge").hidden = !drawn || f.style.value !== "badge";
    if (gateway) models();
    if (!drawn) return;
    const mine = ++turn;
    try {
      const src = await invoke("preview_icon", await iconChoice(f));
      if (mine === turn) $("#preview").src = src;
    } catch (e) {
      $(".error", dialog).textContent = errorText(e);
    }
  };
  $("#preview").alt = t("preview");
  form.onchange = update;
  update();

  ask("#d-config", async () => {
    const claude = f.harness.value === "claude";
    const icon = claude && state.claude_installed ? await iconChoice(f) : { color: f.color.value, badge: null };
    if (config) return invoke("change_icon", { id: config.id, ...icon });
    const autostart = !$(".f-auto", dialog).hidden && f.autostart.checked;
    const gateway = f.kind.value === "gateway" ? { base_url: f.url.value.trim(), secret: secret(), model: f.model.value.trim() || null, budget_usd: f.budget.valueAsNumber || null } : null;
    await invoke("create", {
      new: {
        id: null, profile: profile.id, harness: f.harness.value, name: f.name.value.trim(), gateway, config_dir: folder,
        copy_from: claude ? f.copy_from.value || null : null, isolate: claude && f.isolate.checked, ...icon,
      },
    });
    if (autostart) await saveSettings({}, true);
  });
}

function nameDialog(title, ok, value, submit, onClose) {
  $("#d-rename h2").textContent = title;
  $("#d-rename .ok").textContent = ok;
  const f = ask("#d-rename", (f) => submit(f.name.value.trim()), onClose);
  f.name.value = value;
  f.name.select();
}

// A profile is only useful with a configuration: its form follows.
function newProfile() {
  let id;
  nameDialog(t("new"), t("continue"), "", async (name) => {
    id = await invoke("create_profile", { name });
    state = await invoke("state");
  }, (done) => done && configDialog(state.profiles.find((p) => p.id === id)));
}

function importDialog() {
  importOffered = true;
  $("#candidates").replaceChildren(
    ...state.candidates.map(({ id, name, gateway }) =>
      el("label", { className: "check" },
        el("input", { type: "checkbox", value: id, checked: true }),
        el("span", { textContent: name }),
        el("small", { textContent: t(gateway ? "gateway" : "account") }),
      ),
    ),
  );
  const auto = $("#d-import .f-auto");
  auto.hidden = hasExtraDesktop() || state.autostart;
  ask("#d-import", async (f) => {
    const ids = [...document.querySelectorAll("#candidates input:checked")].map((i) => i.value);
    await invoke("import_profiles", { ids });
    await saveSettings({ import_seen: true }, state.autostart || (ids.length > 0 && !auto.hidden && f.autostart.checked));
  }, (done) => done || state.settings.import_seen || saveSettings({ import_seen: true }).catch((e) => notice(errorText(e))));
}

// A sign-in link opens in any running Claude: wait until the others are closed.
function loginDialog(p) {
  const dialog = $("#d-login");
  $("h2", dialog).textContent = t("login_title", { name: p.name });
  const others = async () => {
    const names = await invoke("other_claudes", { id: p.id });
    $("#login-state").textContent = t(names.length ? "login_help" : "login_ready");
    $("ul", dialog).replaceChildren(...names.map((n) => el("li", { textContent: n })));
    $(".primary", dialog).disabled = names.length > 0;
  };
  const failed = (e) => ($(".error", dialog).textContent = errorText(e));
  const timer = setInterval(() => others().catch(failed), 1500);
  ask("#d-login", () => invoke("open_desktop", { id: p.id }), () => clearInterval(timer));
  $(".primary", dialog).disabled = true;
  others().catch(failed);
}

function connectionDialog(c) {
  const dialog = $("#d-connection");
  $("h2", dialog).textContent = t("connection_title", { name: c.name });
  const f = ask("#d-connection", (f) => invoke("set_connection", { id: c.id, baseUrl: f.url.value.trim(), model: f.model.value.trim() || null }));
  f.url.value = c.base_url ?? "";
  f.model.value = c.model ?? "";
  f.model.required = c.harness === "codex";
  const models = suggestModels(dialog, () => (f.url.value.trim() ? { profile: c.profile, baseUrl: f.url.value.trim(), secret: { existing: c.secret } } : null));
  f.url.onchange = models;
  models();
}

function keyDialog(profile) {
  $("#d-key h2").textContent = t("key_title", { name: profile.name });
  const f = ask("#d-key", async (f) => {
    await invoke("set_secret", { profile: profile.id, secret: f.secret.value, key: f.token.value.trim() });
    notice(t("key_updated", { name: f.secret.selectedOptions[0].textContent }));
  }, () => (f.token.value = ""));
  f.secret.replaceChildren(...profile.secrets.map((x) => el("option", { value: x.id, textContent: x.name })));
  f.token.value = "";
  f.token.focus();
}

// ---- Orca ----

async function openOrca(profile) {
  if (!profile.orca_opened) return orcaDialog(profile);
  const codex = await invoke("open_orca", { id: profile.id });
  if (codex === "todo") orcaDialog(profile, true);
  if (codex === "missing") notice(t("orca_codex_missing"));
}

// What this profile's Orca runs. `manual`: the app could not set its Codex command.
function orcaDialog(profile, manual = false) {
  const dialog = $("#d-orca");
  $("h2", dialog).textContent = t("orca_title", { name: profile.name });
  $(".orca-state", dialog).textContent = t(manual ? "orca_codex_manual" : `orca_codex_${profile.orca}`);
  $(".orca-first", dialog).hidden = profile.orca_opened;
  $(".orca-manual", dialog).hidden = !manual;
  $(".orca-manual .folder span", dialog).textContent = profile.codex_command;
  const copy = $(".copy", dialog);
  copy.textContent = t("copy");
  copy.onclick = async () => {
    await navigator.clipboard.writeText(profile.codex_command);
    copy.textContent = t("copied");
  };
  $(".orca-hooks", dialog).hidden = profile.orca === "missing";
  const f = ask("#d-orca", async () => {
    if ((await invoke("open_orca", { id: profile.id })) === "todo") setTimeout(() => orcaDialog({ ...profile, orca_opened: true }, true));
  });
  f.hooks.checked = profile.orca_hooks;
  f.hooks.onchange = async () => {
    $(".error", dialog).textContent = "";
    try {
      await invoke("set_orca_hooks", { id: profile.id, on: f.hooks.checked });
    } catch (e) {
      f.hooks.checked = !f.hooks.checked;
      $(".error", dialog).textContent = errorText(e);
    }
  };
}

// ---- What the launches use ----

const quoted = (a) => (/^[\w@%+=:,./~•-]+$/.test(a) ? a : `'${a.replaceAll("'", "'\\''")}'`);

function launchView(l) {
  const title = el("h3", { textContent: t(`view_${l.kind}`) });
  if (l.problem) return [title, el("p", { className: "error", textContent: t("view_problem", { error: errorText(l.problem) }) })];
  return [
    title,
    el("h4", { textContent: t("view_command") }),
    el("pre", { textContent: l.command.map(quoted).join(" ") }),
    el("h4", { textContent: t(l.env.length ? "view_env" : "view_env_none") }),
    l.env.length ? el("pre", { textContent: l.env.map(([k, v]) => `${k}=${v}`).join("\n") }) : null,
    el("small", { textContent: [l.removed.length && t("view_removed", { names: l.removed.join(", ") }), t("view_inherited")].filter(Boolean).join(" ") }),
  ];
}

function fileView(f) {
  const notes = [f.part && t("view_part", { part: f.part }), f.state !== "ok" && t(`view_${f.state}`)].filter(Boolean).join(", ");
  const name = [el("code", { textContent: f.path }), notes && el("small", { textContent: notes })].filter(Boolean);
  return f.text ? el("details", {}, el("summary", {}, ...name), el("pre", { textContent: f.text })) : el("p", {}, ...name);
}

function sectionView(s, i) {
  const kind = { claude: "Claude", codex: "Codex", orca: "Orca" }[s.kind];
  return el("details", { className: "group", open: i === 0 },
    el("summary", { textContent: s.name === kind ? kind : `${kind} · ${s.name}` }),
    s.usual ? el("p", { className: "quiet", textContent: t("view_usual") }) : null,
    ...s.launches.flatMap(launchView),
    el("h3", { textContent: t("view_places") }),
    el("dl", {}, ...s.places.flatMap((p) => [el("dt", { textContent: t(`view_${p.kind}`) }), el("dd", { textContent: p.exists ? p.path : `${p.path} (${t("view_missing")})` })])),
    el("h3", { textContent: t("view_files") }),
    ...s.files.map(fileView),
  );
}

async function viewDialog(p) {
  const sections = await invoke("launch_config", { id: p.id });
  $("#d-view h2").textContent = t("view_title", { name: p.name });
  $("#view").replaceChildren(...sections.map(sectionView));
  ask("#d-view", () => {});
}

// `whole`: a profile with all its configurations, rather than one of them.
function removeDialog(p, whole = false) {
  const dialog = $("#d-remove");
  $("h2", dialog).textContent = t("remove_title", { name: p.name });
  const f = ask("#d-remove", (f) => invoke(whole ? "remove_profile" : "remove", { id: p.id, keepData: f.keep.checked }));
  f.keep.checked = whole ? p.configs.some((c) => c.imported) : p.imported;
  // An imported configuration's folders are always kept.
  f.keep.disabled = !whole && p.imported;
  const plan = async () => {
    $(".error", dialog).textContent = "";
    $("dl", dialog).replaceChildren();
    try {
      const r = await invoke(whole ? "profile_removal_plan" : "removal_plan", { id: p.id, keepData: f.keep.checked });
      const part = (key, dirs) => (dirs.length ? [el("dt", { textContent: t(key) }), ...dirs.map((d) => el("dd", { textContent: d }))] : []);
      $("dl", dialog).replaceChildren(...part("remove_trash", r.trash), ...part("remove_delete", r.delete), ...part("remove_keep", r.keep));
      $(".danger", dialog).disabled = false;
    } catch (e) {
      $(".danger", dialog).disabled = true;
      $(".error", dialog).textContent = errorText(e);
    }
  };
  f.keep.onchange = plan;
  plan();
  // Closed windows can leave the profile running, out of sight: quit it from here.
  const note = $(".running-note", dialog);
  note.hidden = !p.running;
  $("span", note).textContent = t("running_note", { name: p.name });
  const quit = $(".quit", note);
  quit.onclick = () => run(quit, async () => {
    await invoke("quit_profile", { id: p.id });
    note.hidden = true;
    $(".error", dialog).textContent = "";
  });
}

// ---- Cards ----

const launch = (p) => (p.first_run ? loginDialog(p) : invoke("open_desktop", { id: p.id }));

function configMenu(c) {
  const own = !["default", "default-codex"].includes(c.id);
  const claude = c.harness === "claude";
  const several = profileOf(c).configs.filter((x) => x.harness === c.harness).length > 1;
  return [
    ["rename", () => nameDialog(t("rename"), t("save"), c.name, (name) => invoke("rename", { id: c.id, name }))],
    own && (!claude || state.claude_installed) && [claude ? "change_icon" : "change_color", () => configDialog(profileOf(c), c)],
    own && c.kind === "gateway" && ["connection", () => connectionDialog(c)],
    c.profile !== "default" && several && !c.main && ["set_main", () => invoke("set_main", { id: c.id })],
    own && c.desktop_dir && c.kind === "account" && ["reconnect", () => loginDialog(c)],
    own && c.running && ["quit_profile", () => invoke("quit_profile", { id: c.id })],
    ["reveal", () => invoke("reveal", { id: c.id })],
    own && ["remove", () => removeDialog(c)],
  ];
}

function profileMenu(p) {
  const own = p.id !== "default";
  return [
    ["rename", () => nameDialog(t("rename"), t("save"), p.name, (name) => invoke("rename_profile", { id: p.id, name }))],
    ["view_config", () => viewDialog(p)],
    p.secrets.length > 0 && ["change_key", () => keyDialog(p)],
    own && p.orca && ["orca_codex", () => orcaDialog(p)],
    own && ["remove", () => removeDialog(p, true)],
  ];
}

function openMenu(list, button) {
  const items = list.filter(Boolean);
  const menu = $("#menu");
  menu.replaceChildren(
    ...items.map(([key, action]) => {
      const b = el("button", { textContent: t(key), role: "menuitem" });
      b.onclick = async () => {
        menu.hidePopover();
        try {
          await action();
        } catch (e) {
          notice(errorText(e));
        }
      };
      return b;
    }),
  );
  menu.onkeydown = (e) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (!step) return;
    e.preventDefault();
    const all = [...menu.children];
    all.at((all.indexOf(document.activeElement) + step) % all.length).focus();
  };
  menu.showPopover();
  const at = button.getBoundingClientRect();
  menu.style.left = `${Math.max(8, at.right - menu.offsetWidth)}px`;
  menu.style.top = `${Math.min(at.bottom + 4, innerHeight - menu.offsetHeight - 8)}px`;
  menu.firstChild.focus();
}

function moreButton(name, list) {
  const more = el("button", { className: "more", textContent: "⋯", ariaLabel: t("more", { name }), ariaHasPopup: "menu" });
  more.onclick = () => openMenu(list(), more);
  return more;
}

// `orca`: the profile's button, on the configuration its Orca uses.
function harness(c, p, orca) {
  const kind = c.harness === "codex" ? "Codex" : "Claude";
  // The card already says the profile's name.
  const named = c.name !== p.name;
  const title = named ? c.name : kind;
  const several = p.id !== "default" && p.configs.filter((x) => x.harness === c.harness).length > 1;
  const about = [title !== kind && kind, t(c.kind), several && c.main && t("main")].filter(Boolean).join(" · ");
  const actions = actionsOf(c, launch);
  if (orca) actions.splice(-1, 0, orca);
  const node = el("article", { className: "harness" },
    iconOf(c),
    el("div", { className: "who" }, el("h3", { textContent: title, title: c.name }), el("p", { textContent: about }), stateOf(c)),
    moreButton(named ? c.name : `${c.name} ${kind}`, () => configMenu(c)),
    gaugesOf(c),
    el("footer", {}, ...actions),
  );
  node.dataset.color = c.color;
  node.classList.toggle("running", c.running);
  return node;
}

function card(p) {
  const add = el("button", { className: "more", textContent: "+", title: t("config_add"), ariaLabel: `${t("config_add")} : ${p.name}` });
  add.onclick = () => configDialog(p);
  const orca = orcaButton(p, openOrca);
  const host = p.configs.find((c) => c.main && c.harness === "claude") ?? p.configs[0];
  const node = el("section", { className: "card", ariaLabel: p.name },
    el("header", {}, el("h2", { textContent: p.name, title: p.name }), add, moreButton(p.name, () => profileMenu(p))),
    ...p.configs.map((c) => harness(c, p, c === host && orca)),
    ...(host ? [] : [el("p", { className: "quiet", textContent: t("profile_empty") }), el("footer", {}, orca)]),
  );
  // As tall as its harnesses: shorter cards fill the column next to it.
  node.style.gridRow = `span ${p.configs.length || 1}`;
  const open = p.configs.find((c) => c.running);
  if (open) node.dataset.color = open.color;
  node.classList.toggle("open", !!open);
  return node;
}

// Programs to install, each with its official page.
function drawMissing(names) {
  const label = { claude: "Claude Code", "claude-desktop": "Claude Desktop", codex: "Codex", orca: "Orca" };
  $("#missing").hidden = !names.length;
  $("#missing").replaceChildren(t("missing"), ...names.map((name) => {
    const b = el("button", { textContent: label[name], title: t("install", { name: label[name] }) });
    b.onclick = () => run(b, () => invoke("open_install", { name }));
    return b;
  }));
}

$("#new").onclick = newProfile;
$("#settings").onclick = () => invoke("show_settings");
$("#import").onclick = importDialog;

start((s) => {
  state = s;
  $("#profiles").replaceChildren(...s.profiles.map(card));
  $("#empty").hidden = s.profiles.length > 1;
  $("#import").hidden = !s.candidates.length;
  drawMissing(s.missing);
  const login = configs().find((c) => c.id === s.login);
  if (login && !$("dialog[open]")) return loginDialog(login);
  if (s.candidates.length && !s.settings.import_seen && !importOffered && !$("dialog[open]")) importDialog();
});
