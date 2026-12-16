//! Menu bar icon, windows, commands for the interface, and the watcher.
use crate::error::{Error, Result, err};
use crate::manage::{self, NewConfig, Removal, SecretChoice};
use crate::orca::{self, CodexState};
use crate::profile::{Color, Config, DEFAULT, Harness, Kind, Paths, Profile, Settings, Store};
use crate::usage::{self, Fetched, Latest};
use crate::{fetch, icon, import, inspect, launch, mac, notify, procs};
use base64::Engine;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, Rect, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_autostart::ManagerExt;

type Strings = HashMap<String, String>;

const PANEL_WIDTH: f64 = 340.;
const REPO: &str = "miseaprix/ai-profile";

// ---- Languages ----

pub(crate) fn pick_lang(setting: Option<&str>, system: &[String], available: &[String]) -> String {
    let wanted = setting.into_iter().chain(system.iter().map(|s| s.split(['-', '_']).next().unwrap_or(s)));
    wanted.into_iter().find(|w| available.iter().any(|a| a == w)).unwrap_or("en").into()
}

/// Every `ui/i18n/*.json`: adding a file adds a language.
fn languages(app: &AppHandle) -> HashMap<String, Strings> {
    let assets = app.asset_resolver();
    let names: Vec<String> = assets.iter().map(|(name, _)| name.trim_start_matches('/').to_string()).collect();
    let code = |n: &str| Some(n.strip_prefix("i18n/")?.strip_suffix(".json")?.to_string());
    names.iter().filter_map(|n| Some((code(n)?, serde_json::from_slice(&assets.get(n.clone())?.bytes).ok()?))).collect()
}

pub(crate) fn system_languages() -> Vec<String> {
    objc2_foundation::NSLocale::preferredLanguages().iter().map(|l| l.to_string()).collect()
}

fn current_lang(app: &AppHandle, all: &HashMap<String, Strings>) -> String {
    let system = system_languages();
    let setting = Store::load(app.state::<Paths>().inner()).ok().and_then(|s| s.settings.lang);
    pick_lang(setting.as_deref(), &system, &all.keys().cloned().collect::<Vec<_>>())
}

fn t(app: &AppHandle, key: &str, name: &str) -> String {
    let all = languages(app);
    let text = all.get(&current_lang(app, &all)).and_then(|s| s.get(key));
    text.map_or(key, String::as_str).replace("{name}", name)
}

// ---- Commands ----

#[derive(Serialize)]
struct View {
    #[serde(flatten)]
    config: Config,
    running: bool,
    icon: Option<String>,
    /// Never signed in: the interface guides the first sign-in.
    first_run: bool,
    /// None: turned off for this configuration.
    left: Option<usage::View>,
}

#[derive(Serialize)]
struct ProfileView {
    #[serde(flatten)]
    profile: Profile,
    configs: Vec<View>,
    /// None: Orca is not installed.
    orca: Option<CodexState>,
    /// What its Orca looks like in the Dock.
    orca_icon: Option<String>,
    /// This profile's Orca has been opened before.
    orca_opened: bool,
    /// Command to give Orca by hand when the app cannot set it.
    codex_command: PathBuf,
}

#[derive(Serialize)]
struct State {
    profiles: Vec<ProfileView>,
    /// Profiles of claude-profile that can be taken over.
    candidates: Vec<import::Candidate>,
    /// Programs that are not installed, by their name in `install_page`.
    missing: Vec<&'static str>,
    settings: Settings,
    claude_installed: bool,
    autostart: bool,
    terminals: Vec<&'static str>,
    /// Configuration whose sign-in guide was requested from the panel.
    login: Option<String>,
}

fn profile_views(paths: &Paths, store: &Store, open: &[procs::Proc], known: &HashMap<String, Latest>, now: i64) -> Vec<ProfileView> {
    let view = |c: &Config| View {
        left: c.usage.then(|| known.get(&c.id).cloned().unwrap_or_default().view(now)),
        running: procs::running(open, c, paths).is_some(),
        icon: std::fs::read(paths.small_icon(&c.id)).ok().map(|b| data_url(&b)),
        first_run: launch::needs_login(c),
        config: c.clone(),
    };
    let profile = |p: &Profile| ProfileView {
        configs: store.configs.iter().filter(|c| c.profile == p.id).map(view).collect(),
        orca: paths.orca_app.exists().then(|| orca::codex_state(paths, store, &p.id)),
        orca_icon: icon::small_orca(paths, orca::color(store, &p.id).filter(|_| p.id != DEFAULT)).map(|b| data_url(&b)),
        orca_opened: p.id == DEFAULT || orca::opened(paths, &p.id),
        codex_command: orca::wrapper(paths, &p.id),
        profile: p.clone(),
    };
    store.profiles.iter().map(profile).collect()
}

fn missing(paths: &Paths) -> Vec<&'static str> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let found = |h| fetch::find(h, &paths.home, &path).is_some();
    let all = [("claude", found(Harness::Claude)), ("claude-desktop", paths.claude_app.exists()), ("codex", found(Harness::Codex)), ("orca", paths.orca_app.exists())];
    all.into_iter().filter(|(_, there)| !there).map(|(name, _)| name).collect()
}

/// Official page to install a program from.
fn install_page(name: &str) -> Result<&'static str> {
    Ok(match name {
        "claude" => "https://code.claude.com/docs/en/setup",
        "claude-desktop" => "https://claude.com/download",
        "codex" => "https://developers.openai.com/codex/cli",
        "orca" => "https://orca.dev",
        _ => return err("not_found", name),
    })
}

fn data_url(png: &[u8]) -> String {
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))
}

fn exe() -> Result<PathBuf> {
    Ok(std::env::current_exe()?)
}

type P<'a> = tauri::State<'a, Paths>;

#[tauri::command(async)]
fn state(app: AppHandle, window: WebviewWindow, paths: P) -> Result<State> {
    let store = Store::load(&paths)?;
    let open = procs::list()?;
    if paths.claude_app.exists() && !paths.small_icon(DEFAULT).exists() {
        let _ = icon::claude_icon(&paths).and_then(|i| manage::save_icon(&paths, DEFAULT, &i));
    }
    let (now, known) = (now(), app.state::<Usage>().0.lock().unwrap().clone());
    Ok(State {
        profiles: profile_views(&paths, &store, &open, &known, now),
        candidates: import::scan(&paths, &store),
        missing: missing(&paths),
        settings: store.settings,
        claude_installed: paths.claude_app.exists(),
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
        terminals: ["iTerm"].into_iter().filter(|t| Path::new(&format!("/Applications/{t}.app")).exists()).collect(),
        login: if window.label() == "main" { app.state::<PendingLogin>().0.lock().unwrap().take() } else { None },
    })
}

#[tauri::command(async)]
fn open_desktop(app: AppHandle, paths: P, id: String) -> Result<()> {
    launch::desktop(&paths, &id)?;
    changed(&app)
}

#[tauri::command(async)]
fn open_orca(app: AppHandle, paths: P, id: String) -> Result<CodexState> {
    let state = orca::open(&paths, &id)?;
    changed(&app)?;
    Ok(state)
}

#[tauri::command(async)]
fn set_orca_hooks(app: AppHandle, paths: P, id: String, on: bool) -> Result<()> {
    orca::set_hooks(&paths, &id, on)?;
    changed(&app)
}

/// What each launch of a profile uses, keys hidden.
#[tauri::command(async)]
fn launch_config(paths: P, id: String) -> Result<Vec<inspect::Section>> {
    inspect::view(&paths, &id)
}

#[tauri::command(async)]
fn open_install(name: String) -> Result<()> {
    std::process::Command::new("/usr/bin/open").arg(install_page(&name)?).status()?;
    Ok(())
}

#[tauri::command(async)]
fn create_profile(app: AppHandle, paths: P, name: String) -> Result<String> {
    let id = manage::create_profile(&paths, &name)?;
    changed(&app)?;
    Ok(id)
}

#[tauri::command(async)]
fn rename_profile(app: AppHandle, paths: P, id: String, name: String) -> Result<()> {
    manage::rename_profile(&paths, &id, &name)?;
    changed(&app)
}

#[tauri::command(async)]
fn profile_removal_plan(paths: P, id: String, keep_data: bool) -> Result<Removal> {
    manage::plan_profile_removal(&paths, &Store::load(&paths)?, &id, keep_data)
}

#[tauri::command(async)]
fn remove_profile(app: AppHandle, paths: P, id: String, keep_data: bool) -> Result<()> {
    manage::remove_profile(&paths, &id, keep_data, &exe()?)?;
    changed(&app)
}

#[tauri::command(async)]
fn import_profiles(app: AppHandle, paths: P, ids: Vec<String>) -> Result<()> {
    let exe = exe()?;
    let done = ids.iter().try_for_each(|id| import::import(&paths, id, &exe));
    changed(&app)?;
    done
}

/// Models a gateway offers, with a key of the profile or one being typed.
#[tauri::command(async)]
fn gateway_models(paths: P, profile: String, base_url: String, secret: SecretChoice) -> Result<Vec<String>> {
    fetch::models(&manage::gateway_to_try(&paths, &profile, &base_url, &secret)?)
}

#[tauri::command(async)]
fn set_connection(app: AppHandle, paths: P, id: String, base_url: String, model: Option<String>) -> Result<()> {
    manage::set_connection(&paths, &id, &base_url, model.as_deref())?;
    changed(&app)
}

#[tauri::command(async)]
fn set_main(app: AppHandle, paths: P, id: String) -> Result<()> {
    manage::set_main(&paths, &id, &exe()?)?;
    changed(&app)
}

#[tauri::command(async)]
fn open_terminal(paths: P, id: String) -> Result<()> {
    launch::terminal(&paths, &id, &[])
}

/// Signs Claude Code in, for a claude.ai profile whose numbers cannot be read.
#[tauri::command(async)]
fn login_claude(app: AppHandle, paths: P, id: String) -> Result<()> {
    launch::terminal(&paths, &id, &["auth", "login"])?;
    poke(&app, Poke::LoginStarted);
    Ok(())
}

#[tauri::command]
fn refresh_usage(app: AppHandle) {
    poke(&app, Poke::Now);
}

#[tauri::command(async)]
fn set_usage(app: AppHandle, paths: P, id: String, usage: bool, budget_usd: Option<f64>) -> Result<()> {
    Store::update(&paths, |s| {
        let p = s.get_mut(&id)?;
        p.usage = usage;
        p.budget_usd = budget_usd.filter(|b| b.is_finite() && *b > 0.);
        Ok(())
    })?;
    poke(&app, Poke::Now);
    changed(&app)
}

/// Version and page of a newer release, if there is one.
#[tauri::command(async)]
fn check_update(app: AppHandle) -> Result<Option<(String, String)>> {
    let current = app.package_info().version.to_string();
    Ok(fetch::latest_release(REPO)?.filter(|(tag, page)| fetch::newer(&current, tag) && is_project_page(page)))
}

fn is_project_page(url: &str) -> bool {
    url.strip_prefix(&format!("https://github.com/{REPO}")).is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '#']))
}

#[tauri::command(async)]
fn open_page(url: String) -> Result<()> {
    if is_project_page(&url) {
        std::process::Command::new("/usr/bin/open").arg(url).status()?;
    }
    Ok(())
}

#[tauri::command(async)]
fn create(app: AppHandle, paths: P, new: NewConfig) -> Result<String> {
    let id = manage::create(&paths, new, &exe()?)?;
    changed(&app)?;
    Ok(id)
}

#[tauri::command(async)]
fn rename(app: AppHandle, paths: P, id: String, name: String) -> Result<()> {
    manage::rename(&paths, &id, &name, &exe()?)?;
    changed(&app)
}

#[tauri::command(async)]
fn change_icon(app: AppHandle, paths: P, id: String, color: Color, badge: Option<Vec<u8>>) -> Result<()> {
    manage::change_icon(&paths, &id, color, badge.as_deref(), &exe()?)?;
    changed(&app)
}

#[tauri::command(async)]
fn preview_icon(paths: P, color: Color, badge: Option<Vec<u8>>) -> Result<String> {
    let badge = badge.as_deref().map(icon::decode).transpose()?;
    Ok(data_url(&icon::encode(&icon::small(&icon::compose(&icon::claude_icon(&paths)?, color, badge.as_ref())))?))
}

#[tauri::command(async)]
fn set_secret(app: AppHandle, paths: P, profile: String, secret: String, key: String) -> Result<()> {
    manage::set_secret(&paths, &profile, &secret, &key)?;
    changed(&app)
}

#[tauri::command(async)]
fn quit_profile(app: AppHandle, paths: P, id: String) -> Result<()> {
    launch::quit(&paths, &id)?;
    changed(&app)
}

#[tauri::command(async)]
fn removal_plan(paths: P, id: String, keep_data: bool) -> Result<Removal> {
    manage::plan_removal(&paths, &Store::load(&paths)?, &id, keep_data)
}

#[tauri::command(async)]
fn remove(app: AppHandle, paths: P, id: String, keep_data: bool) -> Result<()> {
    manage::remove(&paths, &id, keep_data, &exe()?)?;
    changed(&app)
}

/// The system's folder picker, opened on the home folder. None: cancelled.
#[tauri::command(async)]
fn pick_folder(app: AppHandle, window: WebviewWindow, paths: P, title: String) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let picked = app.dialog().file().set_parent(&window).set_directory(&paths.home).set_title(title).blocking_pick_folder()?;
    Some(picked.into_path().ok()?.display().to_string())
}

#[tauri::command(async)]
fn reveal(paths: P, id: String) -> Result<()> {
    let store = Store::load(&paths)?;
    let p = store.get(&id)?;
    let dirs = p.desktop_dir.iter().chain([&p.config_dir]).filter(|d| d.exists());
    std::process::Command::new("/usr/bin/open").arg("-R").args(dirs).status()?;
    // One Explorer window per folder, each selected in its parent.
    Ok(())
}

#[tauri::command(async)]
fn other_claudes(paths: P, id: String) -> Result<Vec<String>> {
    Ok(procs::others(&procs::list()?, &Store::load(&paths)?, &id, &paths))
}

#[tauri::command(async)]
fn set_settings(app: AppHandle, paths: P, settings: Settings, autostart: bool) -> Result<()> {
    let new_interval = Store::update(&paths, |s| {
        let before = std::mem::replace(&mut s.settings, settings);
        Ok(before.interval() != s.settings.interval())
    })?;
    if new_interval {
        poke(&app, Poke::Now);
    }
    let auto = app.autolaunch();
    if auto.is_enabled().unwrap_or(false) != autostart {
        let done = if autostart { auto.enable() } else { auto.disable() };
        done.map_err(|e| Error::new("io", e))?;
    }
    if let Some(tray) = app.tray_by_id("tray") {
        let _ = tray.set_menu(Some(tray_menu(&app).map_err(|e| Error::new("io", e))?));
    }
    show_percent(&app);
    changed(&app)
}

#[derive(Serialize)]
struct I18n {
    lang: String,
    version: String,
    strings: Strings,
    available: Vec<(String, String)>,
}

#[tauri::command(async)]
fn i18n(app: AppHandle) -> I18n {
    let mut all = languages(&app);
    let lang = current_lang(&app, &all);
    let mut available: Vec<_> = all.iter().map(|(code, s)| (code.clone(), s.get("language_name").cloned().unwrap_or_default())).collect();
    available.sort();
    I18n { version: app.package_info().version.to_string(), strings: all.remove(&lang).unwrap_or_default(), lang, available }
}

#[tauri::command(async)]
fn show_window(app: AppHandle, login: Option<String>) {
    *app.state::<PendingLogin>().0.lock().unwrap() = login;
    hide_panel(&app);
    show_main(&app);
    let _ = changed(&app);
}

#[tauri::command]
fn panel_height(window: WebviewWindow, height: f64) {
    let _ = window.set_size(tauri::LogicalSize::new(PANEL_WIDTH, height.clamp(80., 640.)));
}

#[tauri::command]
fn close_panel(app: AppHandle) {
    hide_panel(&app);
}

fn changed(app: &AppHandle) -> Result<()> {
    app.emit("changed", ()).map_err(|e| Error::new("io", e))
}

// ---- Windows and menu bar ----

/// When the panel last closed: the click that closes it must not reopen it.
#[derive(Default)]
struct PanelClosed(Mutex<Option<Instant>>);

#[derive(Default)]
struct PendingLogin(Mutex<Option<String>>);

fn show(app: &AppHandle, label: &str, page: &str, (width, height): (f64, f64), resizable: bool) {
    let window = app.get_webview_window(label).map_or_else(
        || {
            WebviewWindowBuilder::new(app, label, WebviewUrl::App(page.into()))
                .title("ai-profile")
                .inner_size(width, height)
                .min_inner_size(440., 360.)
                .resizable(resizable)
                .background_color(tauri::window::Color(7, 11, 24, 255))
                .build()
        },
        Ok,
    );
    if let Ok(w) = window {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn show_main(app: &AppHandle) {
    show(app, "main", "index.html", (760., 560.), true);
}

// Async: the answers come back on another thread, never on the main one.
#[tauri::command(async)]
fn notifications() -> &'static str {
    notify::access()
}

#[tauri::command(async)]
fn ask_notifications() -> &'static str {
    notify::ask()
}

#[tauri::command]
fn notification_settings(app: AppHandle) {
    notify::open_settings(&app.config().identifier);
}

#[tauri::command]
fn test_notification(app: AppHandle) {
    notify::send(&app, &t(&app, "notifications_test_body", ""));
}

#[tauri::command(async)]
fn show_settings(app: AppHandle) {
    hide_panel(&app);
    show(&app, "settings", "settings.html", (560., 600.), false);
}

fn hide_panel(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("panel")
        && w.is_visible().unwrap_or(false)
    {
        let _ = w.hide();
        *app.state::<PanelClosed>().0.lock().unwrap() = Some(Instant::now());
    }
}

fn toggle_panel(app: &AppHandle, icon: Rect) {
    let Some(w) = app.get_webview_window("panel") else { return };
    let just_closed = app.state::<PanelClosed>().0.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_millis(300));
    if w.is_visible().unwrap_or(false) {
        return hide_panel(app);
    }
    if just_closed {
        return;
    }
    let (pos, size): (PhysicalPosition<f64>, tauri::PhysicalSize<f64>) = (icon.position.to_physical(1.), icon.size.to_physical(1.));
    let screen = app.monitor_from_point(pos.x, pos.y).ok().flatten();
    let scale = screen.as_ref().map_or(1., |m| m.scale_factor());
    let width = PANEL_WIDTH * scale;
    let mut x = pos.x + size.width / 2. - width / 2.;
    if let Some(m) = &screen {
        let left = m.position().x as f64;
        x = x.min(left + m.size().width as f64 - width - 8. * scale).max(left + 8. * scale);
    }
    let y = pos.y + size.height + 4. * scale;
    let _ = w.set_position(PhysicalPosition::new(x, y));
    let _ = changed(app);
    let _ = w.show();
    let _ = w.set_focus();
}

fn tray_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let open = MenuItem::with_id(app, "open", t(app, "open_window", ""), true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", t(app, "settings", ""), true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", t(app, "quit", ""), true, None::<&str>)?;
    Menu::with_items(app, &[&open, &settings, &quit])
}

fn setup(app: &AppHandle, hidden: bool) -> tauri::Result<()> {
    notify::setup();
    WebviewWindowBuilder::new(app, "panel", WebviewUrl::App("panel.html".into()))
        .inner_size(PANEL_WIDTH, 200.)
        .decorations(false)
        .transparent(true)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible_on_all_workspaces(true)
        .visible(false)
        .build()?;
    let tray = TrayIconBuilder::with_id("tray").icon_templated(tauri::include_image!("icons/tray.png"));
    tray
        .tooltip("ai-profile")
        .menu(&tray_menu(app)?)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "quit" => app.exit(0),
            "settings" => show_settings(app.clone()),
            _ => show_main(app),
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, rect, .. } = e {
                toggle_panel(tray.app_handle(), rect);
            }
        })
        .build(app)?;
    if !hidden {
        show_main(app);
    }
    let paths = app.state::<Paths>();
    for p in Store::load(&paths).map(|s| s.configs).unwrap_or_default() {
        let readings = usage::last(&paths, &p.id);
        app.state::<Usage>().0.lock().unwrap().insert(p.id, Latest { readings, ..Latest::default() });
    }
    let (send, pokes) = mpsc::channel();
    app.manage(Poker(Mutex::new(send)));
    let [a, b, c] = [(); 3].map(|_| app.clone());
    std::thread::spawn(move || watch(&a));
    std::thread::spawn(move || read_usage(&b, &pokes));
    std::thread::spawn(move || announce_updates(&c));
    Ok(())
}

// ---- Usage ----

#[derive(Default)]
struct Usage(Mutex<HashMap<String, Latest>>);

enum Poke {
    Now,
    /// Read often for a while, to notice the end of a sign-in.
    LoginStarted,
}

struct Poker(Mutex<mpsc::Sender<Poke>>);

fn poke(app: &AppHandle, p: Poke) {
    let _ = app.state::<Poker>().0.lock().unwrap().send(p);
}

fn now() -> i64 {
    chrono::Local::now().timestamp()
}

fn fetch_usage(paths: &Paths, p: &Config) -> Fetched {
    match (p.kind, launch::gateway_env(paths, p)) {
        (Kind::Account, _) if p.harness == Harness::Codex => Fetched::Unavailable("no_limits".into()),
        (Kind::Account, _) => fetch::read_claude_usage(p, paths, now()),
        (Kind::Gateway, Ok(Some(env))) => fetch::gateway_usage(&env, p.budget_usd, now()),
        (Kind::Gateway, _) => Fetched::Unavailable("env".into()),
    }
}

/// Keeps one entry per profile. True when a new one has to be read.
fn follow(known: &mut HashMap<String, Latest>, ids: &[String]) -> bool {
    known.retain(|id, _| ids.contains(id));
    let before = known.len();
    for id in ids {
        known.entry(id.clone()).or_default();
    }
    known.len() > before
}

/// Changes when a number grows old or its period ends, even without a new reading.
fn gauge_states(known: &HashMap<String, Latest>, ids: &[String], now: i64) -> Vec<usage::GaugeState> {
    ids.iter().filter_map(|id| known.get(id)).flat_map(|l| &l.readings).map(|r| usage::gauge_state(r, now)).collect()
}

/// Timers stop while the Mac sleeps, the clock does not.
fn woke_up(last_tick: i64, now: i64) -> bool {
    now - last_tick > 30
}

fn read_usage(app: &AppHandle, pokes: &mpsc::Receiver<Poke>) {
    let paths = app.state::<Paths>().inner().clone();
    let known = app.state::<Usage>();
    let mut often_until = Instant::now();
    loop {
        let store = Store::load(&paths);
        std::thread::scope(|s| {
            for p in store.iter().flat_map(|s| &s.configs).filter(|p| p.usage) {
                let (paths, known) = (&paths, &known);
                s.spawn(move || {
                    let got = fetch_usage(paths, p);
                    // Removed meanwhile: leave nothing behind.
                    if !Store::load(paths).is_ok_and(|s| s.get(&p.id).is_ok()) {
                        return;
                    }
                    if let Fetched::Ok(readings) = &got {
                        let _ = usage::append(paths, &p.id, readings);
                    }
                    known.0.lock().unwrap().entry(p.id.clone()).or_default().update(got);
                    let _ = changed(app);
                    show_percent(app);
                });
            }
        });
        let signing_in = Instant::now() < often_until && known.0.lock().unwrap().values().any(|l| l.problem.as_deref() == Some("login"));
        let wait = if signing_in { Duration::from_secs(10) } else { store.map(|s| s.settings).unwrap_or_default().interval() };
        for p in pokes.recv_timeout(wait).into_iter().chain(pokes.try_iter()) {
            if let Poke::LoginStarted = p {
                often_until = Instant::now() + Duration::from_secs(180);
            }
        }
    }
}

/// The chosen percentage, next to the menu bar icon.
fn show_percent(app: &AppHandle) {
    let choice = Store::load(app.state::<Paths>().inner()).ok().and_then(|s| {
        let m = s.settings.menubar.clone()?;
        s.get(&m.id).is_ok_and(|p| p.usage).then_some(m)
    });
    let left = choice.and_then(|m| app.state::<Usage>().0.lock().unwrap().get(&m.id)?.percent(m.window, now()));
    if let Some(tray) = app.tray_by_id("tray") {
        let text = left.map_or(String::new(), |n| t(app, "percent", &n.to_string()));
        // An empty title, not None: macOS would keep the previous one.
        let _ = tray.set_title(Some(text));
    }
}

/// Once a day, one notification per version.
fn announce_updates(app: &AppHandle) {
    let paths = app.state::<Paths>().inner().clone();
    let mut told = None;
    loop {
        if Store::load(&paths).is_ok_and(|s| s.settings.update_check)
            && let Ok(Some((tag, _))) = check_update(app.clone())
            && told.as_ref() != Some(&tag)
        {
            notify::send(app, &t(app, "update_available", tag.trim_start_matches('v')));
            told = Some(tag);
        }
        std::thread::sleep(Duration::from_secs(24 * 60 * 60));
    }
}

// ---- Watcher ----

/// Stops reopening a profile that keeps coming back on the wrong one.
#[derive(Default)]
struct StrayGuard(HashMap<String, Vec<Instant>>);

impl StrayGuard {
    fn allow(&mut self, id: &str, now: Instant) -> bool {
        let times = self.0.entry(id.into()).or_default();
        times.retain(|t| now.duration_since(*t) < Duration::from_secs(300));
        if times.len() >= 3 {
            return false;
        }
        times.push(now);
        true
    }
}

fn watch(app: &AppHandle) {
    let paths = app.state::<Paths>().inner().clone();
    if let (Ok(store), Ok(exe)) = (Store::load(&paths), exe()) {
        // The app may have moved since the launchers and Orca's scripts were written.
        for p in &store.profiles {
            let _ = orca::write_wrapper(&paths, &store, &p.id, &exe);
        }
        for p in store.configs.iter().filter(|p| !p.is_default() && p.desktop_dir.is_some()) {
            // An icon can be missing: drawn by a copy of the app that ran inside another app's container.
            let missing = !paths.icon(&p.id).exists();
            if missing {
                let _ = manage::write_icon(&paths, p, None);
            }
            if missing || !mac::launcher_is_current(&paths, p, &exe) {
                let _ = mac::write_launcher(&paths, p, &exe);
            }
        }
    }
    let mut guard = StrayGuard::default();
    let mut told: Vec<i32> = vec![];
    let mut last = None;
    let mut last_tick = now();
    loop {
        let tick = now();
        if woke_up(last_tick, tick) {
            poke(app, Poke::Now);
        }
        last_tick = tick;
        if let (Ok(store), Ok(open)) = (Store::load(&paths), procs::list()) {
            for (x, id) in procs::strays(&open, &store, &paths) {
                let name = store.get(&id).map(|p| p.name.clone()).unwrap_or_default();
                let fixed = !told.contains(&x.pid) && guard.allow(&id, Instant::now()) && launch::desktop(&paths, &id).is_ok();
                if fixed || !told.contains(&x.pid) {
                    let key = if fixed { "stray_fixed" } else { "stray_failed" };
                    notify::send(app, &t(app, key, &name));
                }
                if !fixed {
                    told.push(x.pid);
                }
            }
            let running: Vec<bool> = store.configs.iter().map(|p| procs::running(&open, p, &paths).is_some()).collect();
            let ids: Vec<String> = store.configs.iter().map(|p| p.id.clone()).collect();
            let (added, states) = {
                let usage = app.state::<Usage>();
                let mut known = usage.0.lock().unwrap();
                (follow(&mut known, &ids), gauge_states(&known, &ids, tick))
            };
            if added {
                poke(app, Poke::Now);
            }
            let seen = Some((running, store.configs, states));
            if seen != last {
                let _ = changed(app);
                show_percent(app);
                last = seen;
            }
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}

pub fn run(hidden: bool) {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| show_main(app)))
        .plugin(tauri_plugin_autostart::Builder::new().args(["--hidden"]).build())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(Paths::system())
        .manage(PanelClosed::default())
        .manage(Usage::default())
        .manage(PendingLogin::default())
        .invoke_handler(tauri::generate_handler![
            state, create_profile, rename_profile, profile_removal_plan, remove_profile, import_profiles, gateway_models, set_connection, set_main,
            set_orca_hooks, launch_config, open_install, open_desktop, open_orca, open_terminal, create, rename, change_icon, preview_icon, set_secret, removal_plan, quit_profile,
            remove, reveal, pick_folder, other_claudes, set_settings, i18n, show_window, panel_height, close_panel,
            login_claude, refresh_usage, set_usage, check_update, open_page, show_settings,
            notifications, ask_notifications, notification_settings, test_notification
        ])
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                let _ = window.hide();
            }
            WindowEvent::Focused(false) if window.label() == "panel" => hide_panel(window.app_handle()),
            _ => {}
        })
        .setup(move |app| {
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            Ok(setup(app.handle(), hidden)?)
        })
        .build(tauri::generate_context!())
        .expect("ai-profile cannot start")
        .run(|_app, _event| {
            if let tauri::RunEvent::Reopen { .. } = _event {
                show_main(_app);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::CODES;

    fn files() -> Vec<(String, Strings)> {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../ui/i18n");
        std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).map(|p| (p.display().to_string(), serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap())).collect()
    }
    fn params(s: &str) -> Vec<&str> {
        let mut v: Vec<_> = s.split('{').skip(1).filter_map(|x| x.split('}').next()).collect();
        v.sort();
        v
    }

    #[test]
    fn views_never_hold_a_key() {
        let d = tempfile::tempdir().unwrap();
        let p = crate::profile::testing::paths(d.path());
        let exe = Path::new("/x/ai-profile");
        manage::create_profile(&p, "Compagnie").unwrap();
        let new = serde_json::json!({"id": null, "profile": "compagnie", "harness": "claude", "name": "Compagnie", "color": "blue", "badge": null,
            "gateway": {"base_url": "https://gw.test", "secret": {"new": {"name": "CompagnieGPT", "key": "SECRET"}}, "model": "m1"}});
        manage::create(&p, serde_json::from_value(new).unwrap(), exe).unwrap();
        let store = Store::load(&p).unwrap();
        let v = serde_json::to_value(profile_views(&p, &store, &[], &HashMap::new(), 0)).unwrap();
        assert!(!v.to_string().contains("SECRET"));
        assert_eq!((&v[0]["id"], v[0]["configs"].as_array().unwrap().len()), (&"default".into(), 2));
        assert_eq!((&v[1]["name"], &v[1]["secrets"][0]["name"], &v[1]["configs"][0]["base_url"]), (&"Compagnie".into(), &"CompagnieGPT".into(), &"https://gw.test".into()));
        // Orca is not installed here.
        assert!(v[1]["orca"].is_null());
        std::fs::create_dir_all(&p.orca_app).unwrap();
        let v = serde_json::to_value(profile_views(&p, &store, &[], &HashMap::new(), 0)).unwrap();
        assert_eq!((&v[0]["orca"], &v[1]["orca"], &v[1]["orca_opened"]), (&"ready".into(), &"missing".into(), &false.into()));
    }

    #[test]
    fn install_links_are_fixed() {
        for name in ["claude", "claude-desktop", "codex", "orca"] {
            assert!(install_page(name).unwrap().starts_with("https://"));
        }
        assert_eq!(install_page("https://evil.test").unwrap_err().code, "not_found");
    }

    #[test]
    fn languages_are_complete() {
        let all = files();
        let (_, en) = all.iter().find(|(f, _)| f.ends_with("en.json")).unwrap();
        for (file, lang) in &all {
            for (k, v) in en {
                let t = lang.get(k).unwrap_or_else(|| panic!("{file}: {k} missing"));
                assert!(!t.trim().is_empty(), "{file}: {k} empty");
                assert_eq!(params(t), params(v), "{file}: {k}");
            }
            assert_eq!(lang.len(), en.len(), "{file}: unknown keys");
        }
        for (code, _) in CODES {
            assert!(en.contains_key(&format!("error.{code}")), "error.{code}");
        }
    }

    #[test]
    fn language_choice() {
        let available = ["en".to_string(), "fr".into()];
        let pick = |set, sys: &[&str]| pick_lang(set, &sys.iter().map(|s| s.to_string()).collect::<Vec<_>>(), &available);
        assert_eq!(pick(None, &["fr-FR"]), "fr");
        assert_eq!(pick(None, &["de-DE"]), "en");
        assert_eq!(pick(None, &["de-DE", "fr-CA"]), "fr");
        assert_eq!(pick(Some("en"), &["fr-FR"]), "en");
        assert_eq!(pick(Some("xx"), &["fr-FR"]), "fr");
    }

    #[test]
    fn stray_guard_stops_loops() {
        let mut g = StrayGuard::default();
        let t = Instant::now();
        assert_eq!([0, 10, 20, 30].map(|s| g.allow("a", t + Duration::from_secs(s))), [true, true, true, false]);
        assert!(g.allow("b", t));
        assert!(g.allow("a", t + Duration::from_secs(400)));
    }

    #[test]
    fn only_the_project_pages_open() {
        for ok in ["", "/releases/tag/v0.1.2", "#readme"] {
            assert!(is_project_page(&format!("https://github.com/miseaprix/ai-profile{ok}")), "{ok}");
        }
        for bad in ["https://evil.example", "https://github.com/miseaprix/ai-profile.evil", "file:///etc", "https://github.com/miseaprix/ai-profile-x/y"] {
            assert!(!is_project_page(bad), "{bad}");
        }
    }

    #[test]
    fn numbers_expire_without_a_new_reading() {
        let mut x = Latest::default();
        x.update(Fetched::Ok(vec![usage::month_reading(1., Some(10.), 1_796_757_641)]));
        let known = HashMap::from([("a".to_string(), x)]);
        let ids = ["a".to_string()];
        let at = |min: i64| gauge_states(&known, &ids, 1_796_757_641 + min * 60);
        assert_eq!(at(0), at(10));
        assert_ne!(at(0), at(16));
        assert_ne!(at(16), at(60 * 24 * 40));
        assert!(!woke_up(100, 103) && !woke_up(100, 120) && woke_up(100, 3700));
    }

    #[test]
    fn new_profiles_are_read_and_removed_ones_forgotten() {
        let mut known = HashMap::new();
        assert!(follow(&mut known, &["a".into()]));
        assert!(!follow(&mut known, &["a".into()]));
        known.get_mut("a").unwrap().problem = None;
        assert!(!follow(&mut known, &[]));
        assert!(follow(&mut known, &["a".into()]));
        assert_eq!(known["a"].problem.as_deref(), Some("loading"));
    }
}
