import { $, actionsOf, el, errorText, gaugesOf, iconOf, invoke, notice, run, start, stateOf, t } from "./app.js";

const COLORS = ["orange", "red", "amber", "green", "cyan", "blue", "violet", "pink"];
let state;
let importOffered = false;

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

const hasExtraDesktop = () => state.profiles.some((p) => p.id !== "default" && p.desktop_dir);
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

// Creation and icon change share one form.
function profileDialog(profile) {
  const dialog = $("#d-profile");
  const form = $("form", dialog);
  form.reset();
  $("h2", dialog).textContent = profile ? `${t("change_icon")} : ${profile.name}` : t("new");
  $(".ok", dialog).textContent = t(profile ? "save" : "create");
  $("#colors").replaceChildren(
    ...COLORS.map((color) => {
      const label = el("label", { title: t(`color_${color}`) }, el("input", { type: "radio", name: "color", value: color, ariaLabel: t(`color_${color}`) }));
      label.dataset.color = color;
      return label;
    }),
  );
  const f = form.elements;
  f.color.value = profile?.color ?? COLORS.filter((c) => !state.profiles.some((p) => p.color === c))[0] ?? "violet";
  if (profile) {
    f.name.value = profile.name;
    f.style.value = profile.icon_style;
  }
  for (const n of dialog.querySelectorAll(".f-new")) n.hidden = !!profile;
  $(".f-icon", dialog).hidden = !state.claude_installed;
  $(".f-auto", dialog).hidden = !!profile || hasExtraDesktop() || state.autostart;

  f.copy_from.replaceChildren(
    el("option", { value: "", textContent: t("copy_none") }),
    ...state.profiles.map((p) => el("option", { value: p.id, textContent: p.name })),
  );
  let folder = null;
  const showFolder = () => {
    $("#folder").textContent = folder ?? t("folder_default");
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
    const gateway = !profile && f.kind.value === "gateway";
    $(".f-gw", dialog).hidden = !gateway;
    f.url.required = f.token.required = gateway;
    $("#badge").hidden = f.style.value !== "badge";
    if (!state.claude_installed) return;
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

  ask("#d-profile", async () => {
    const icon = state.claude_installed ? await iconChoice(f) : { color: f.color.value, badge: null };
    if (profile) return invoke("change_icon", { id: profile.id, ...icon });
    const gateway = f.kind.value === "gateway";
    const autostart = !$(".f-auto", dialog).hidden && f.autostart.checked;
    const gw = gateway ? { base_url: f.url.value.trim(), token: f.token.value.trim(), budget_usd: f.budget.valueAsNumber || null } : null;
    await invoke("create", {
      new: { id: null, name: f.name.value.trim(), kind: f.kind.value, gateway: gw, copy_from: f.copy_from.value || null, config_dir: folder, isolate: f.isolate.checked, ...icon },
    });
    if (autostart) await saveSettings({}, true);
  });
}

function importDialog() {
  importOffered = true;
  $("#candidates").replaceChildren(
    ...state.candidates.map(({ profile, checked, history_notice }) =>
      el("label", { className: "check" },
        el("input", { type: "checkbox", value: profile.id, checked }),
        el("span", { textContent: profile.name }),
        el("small", { textContent: history_notice ? t("import_history") : t("terminal_only") }),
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

function gatewayDialog(p) {
  $("#d-gateway h2").textContent = t("gateway_title", { name: p.name });
  const f = ask("#d-gateway", async (f) => {
    await invoke("set_gateway", { id: p.id, baseUrl: f.url.value.trim(), token: f.token.value.trim() });
    notice(t("key_updated", { name: p.name }));
  });
  f.url.value = p.gateway_url ?? "";
  f.token.value = "";
  f.token.focus();
}

function renameDialog(p) {
  const f = ask("#d-rename", (f) => invoke("rename", { id: p.id, name: f.name.value.trim() }));
  f.name.value = p.name;
  f.name.select();
}

function removeDialog(p) {
  const dialog = $("#d-remove");
  $("h2", dialog).textContent = t("remove_title", { name: p.name });
  const f = ask("#d-remove", (f) => invoke("remove", { id: p.id, keepData: f.keep.checked }));
  f.keep.checked = p.imported;
  const plan = async () => {
    $(".error", dialog).textContent = "";
    $("dl", dialog).replaceChildren();
    try {
      const r = await invoke("removal_plan", { id: p.id, keepData: f.keep.checked });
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

function openMenu(p, button) {
  const own = p.id !== "default";
  const items = [
    ["rename", () => renameDialog(p)],
    own && state.claude_installed && ["change_icon", () => profileDialog(p)],
    own && p.kind === "gateway" && ["update_key", () => gatewayDialog(p)],
    own && p.desktop_dir && p.kind === "account" && ["reconnect", () => loginDialog(p)],
    own && p.running && ["quit_profile", () => invoke("quit_profile", { id: p.id })],
    ["reveal", () => invoke("reveal", { id: p.id })],
    own && ["remove", () => removeDialog(p)],
  ].filter(Boolean);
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

function card(p) {
  const more = el("button", { className: "more", textContent: "⋯", ariaLabel: t("more", { name: p.name }), ariaHasPopup: "menu" });
  more.onclick = () => openMenu(p, more);
  const warning = p.env_warning && el("p", { className: "warning", textContent: `${t("env_warning")} ` });
  if (warning) {
    const fix = el("button", { textContent: t("env_fix") });
    fix.onclick = () => run(fix, () => invoke("fix_env_permissions", { id: p.id }));
    warning.append(fix);
  }
  const node = el("article", { className: "card" },
    iconOf(p),
    el("div", { className: "who" }, el("h2", { textContent: p.name, title: p.name }), el("p", { textContent: t(p.kind) }), stateOf(p)),
    more,
    gaugesOf(p),
    warning || null,
    el("footer", {}, ...actionsOf(p, launch)),
  );
  node.dataset.color = p.color;
  node.classList.toggle("running", p.running);
  return node;
}

$("#new").onclick = () => profileDialog();
$("#settings").onclick = () => invoke("show_settings");
$("#import").onclick = importDialog;

start((s) => {
  state = s;
  $("#profiles").replaceChildren(...s.profiles.map(card));
  $("#empty").hidden = s.profiles.length > 1;
  $("#import").hidden = !s.candidates.length;
  if (!s.claude_installed) notice(t("no_claude"));
  const login = s.profiles.find((p) => p.id === s.login);
  if (login && !$("dialog[open]")) return loginDialog(login);
  if (s.candidates.length && !s.settings.import_seen && !importOffered) importDialog();
});
