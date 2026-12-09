//! Usage readings: what Claude Code and gateways report, and how a gauge shows it.
use crate::error::{Error, Result};
use crate::profile::{Paths, write_private};
use chrono::{Datelike, Local, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io::{BufRead, BufReader, Write};

const DAY: i64 = 24 * 60 * 60;

/// After this, a reading is shown as old: 15 minutes, plus the time to read again.
const STALE_AFTER: i64 = 15 * 60 + 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Window {
    #[serde(rename = "5h")]
    FiveHour,
    #[serde(rename = "7d")]
    SevenDay,
    #[serde(rename = "month")]
    Month,
}

impl Window {
    /// Length of the period that ends at `resets_at`.
    pub fn minutes(self, resets_at: i64) -> i64 {
        match self {
            Window::FiveHour => 5 * 60,
            Window::SevenDay => 7 * 24 * 60,
            Window::Month => (resets_at - month_start(resets_at - 1)) / 60,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    pub window: Window,
    /// None: a gateway without a budget, only the amount spent is known.
    pub used_pct: Option<f64>,
    /// None: the period starts with the next message.
    pub resets_at: Option<i64>,
    pub used_usd: Option<f64>,
    pub limit_usd: Option<f64>,
    /// When it was read.
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum Fetched {
    Ok(Vec<Reading>),
    LoginNeeded,
    Unavailable(String),
}

pub fn parse_time(s: &str) -> Option<i64> {
    Some(chrono::DateTime::parse_from_rfc3339(s).ok()?.timestamp())
}

/// The `get_usage` answer of Claude Code.
pub fn parse_claude(json: &Value, now: i64) -> Fetched {
    let signed_out = json.get("subscription_type").is_some_and(Value::is_null) && json.get("rate_limits_available") == Some(&Value::Bool(false));
    if signed_out {
        return Fetched::LoginNeeded;
    }
    let limits = &json["rate_limits"];
    let read = |key: &str, window| {
        let w = &limits[key];
        let used = w["utilization_precise"].as_f64().or(w["utilization"].as_f64())?;
        let resets_at = match &w["resets_at"] {
            Value::Null => None,
            date => Some(parse_time(date.as_str()?)?),
        };
        resets_at.is_none_or(|t| t > now).then_some(Reading { window, used_pct: Some(used), resets_at, used_usd: None, limit_usd: None, at: now })
    };
    let readings: Vec<_> = [("five_hour", Window::FiveHour), ("seven_day", Window::SevenDay)].into_iter().filter_map(|(k, w)| read(k, w)).collect();
    if readings.is_empty() { Fetched::Unavailable("no_limits".into()) } else { Fetched::Ok(readings) }
}

pub struct GatewayPage {
    pub spend: f64,
    pub more: bool,
}

/// One page of `/user/daily/activity`. None when anything is not as expected.
pub fn parse_gateway_page(json: &Value, page: u32) -> Option<GatewayPage> {
    let rows = json["results"].as_array()?;
    let spend = rows.iter().map(|r| r["metrics"]["spend"].as_f64()).sum::<Option<f64>>()?;
    let meta = &json["metadata"];
    let (has_more, pages) = (meta["has_more"].as_bool(), meta["total_pages"].as_u64().map(|n| n > page as u64));
    // Without either, the total could be cut short.
    has_more.or(pages)?;
    Some(GatewayPage { spend, more: has_more == Some(true) || pages == Some(true) })
}

fn month_start(t: i64) -> i64 {
    let d = Local.timestamp_opt(t, 0).earliest().expect("valid time");
    Local.with_ymd_and_hms(d.year(), d.month(), 1, 0, 0, 0).earliest().expect("valid month").timestamp()
}

fn next_month(t: i64) -> i64 {
    let d = Local.timestamp_opt(t, 0).earliest().expect("valid time");
    let (y, m) = if d.month() == 12 { (d.year() + 1, 1) } else { (d.year(), d.month() + 1) };
    Local.with_ymd_and_hms(y, m, 1, 0, 0, 0).earliest().expect("valid month").timestamp()
}

/// The month spent on a gateway, against its budget if there is one.
pub fn month_reading(spend: f64, budget: Option<f64>, now: i64) -> Reading {
    let budget = budget.filter(|b| *b > 0.);
    Reading {
        window: Window::Month,
        used_pct: budget.map(|b| (spend / b * 10000.).round() / 100.),
        resets_at: Some(next_month(now)),
        used_usd: Some(spend),
        limit_usd: budget,
        at: now,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GaugeState {
    Fresh,
    Stale,
    Unavailable,
}

pub fn gauge_state(r: &Reading, now: i64) -> GaugeState {
    if r.resets_at.is_some_and(|t| now >= t) {
        GaugeState::Unavailable
    } else if now - r.at > STALE_AFTER {
        GaugeState::Stale
    } else {
        GaugeState::Fresh
    }
}

/// Share of the period elapsed minus share used: positive means ahead.
pub fn pace(r: &Reading, now: i64) -> Option<f64> {
    let (used, resets_at) = (r.used_pct?, r.resets_at?);
    let length = (r.window.minutes(resets_at) * 60) as f64;
    let elapsed = ((length - (resets_at - now) as f64) / length * 100.).clamp(0., 100.);
    Some(elapsed - used)
}

// ---- What the interface shows ----

#[derive(Debug, Serialize)]
pub struct Gauge {
    pub window: Window,
    pub state: GaugeState,
    pub remaining_pct: Option<f64>,
    pub remaining_usd: Option<f64>,
    pub used_usd: Option<f64>,
    pub limit_usd: Option<f64>,
    pub resets_at: Option<i64>,
    pub at: i64,
    pub pace: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct View {
    pub gauges: Vec<Gauge>,
    /// "loading", "login", or why the last reading failed.
    pub problem: Option<String>,
}

/// Last known numbers of a profile. A failed reading does not erase them: they grow old.
#[derive(Debug, Clone)]
pub struct Latest {
    pub readings: Vec<Reading>,
    pub problem: Option<String>,
}

impl Default for Latest {
    fn default() -> Self {
        Latest { readings: vec![], problem: Some("loading".into()) }
    }
}

impl Latest {
    pub fn update(&mut self, got: Fetched) {
        match got {
            Fetched::Ok(readings) => *self = Latest { readings, problem: None },
            Fetched::LoginNeeded => *self = Latest { readings: vec![], problem: Some("login".into()) },
            Fetched::Unavailable(reason) => self.problem = Some(reason),
        }
    }

    pub fn view(&self, now: i64) -> View {
        let gauge = |r: &Reading| Gauge {
            window: r.window,
            state: gauge_state(r, now),
            remaining_pct: r.used_pct.map(|u| (100. - u).max(0.)),
            remaining_usd: r.limit_usd.zip(r.used_usd).map(|(l, u)| (l - u).max(0.)),
            used_usd: r.used_usd,
            limit_usd: r.limit_usd,
            resets_at: r.resets_at,
            at: r.at,
            pace: pace(r, now),
        };
        View { gauges: self.readings.iter().map(gauge).collect(), problem: self.problem.clone() }
    }

    /// For the menu bar, which cannot say that a number is old: fresh ones only.
    pub fn percent(&self, window: Window, now: i64) -> Option<i64> {
        let g = self.view(now).gauges.into_iter().find(|g| g.window == window && g.state == GaugeState::Fresh)?;
        Some(g.remaining_pct?.round() as i64)
    }
}

// ---- History: one JSON line per reading, kept 35 days ----

fn parse_line(line: &str) -> Option<Reading> {
    serde_json::from_str(line).ok()
}

pub fn append(paths: &Paths, id: &str, readings: &[Reading]) -> Result<()> {
    let Some(now) = readings.iter().map(|r| r.at).max() else { return Ok(()) };
    let file = paths.usage(id);
    crate::launch::create_private_dir(file.parent().expect("has a parent"))?;
    let first = fs::File::open(&file).ok().and_then(|f| BufReader::new(f).lines().next()?.ok());
    // Rewritten once a day at most: past day 36, back to 35.
    if first.is_some_and(|l| parse_line(&l).is_none_or(|r| now - r.at > 36 * DAY)) {
        let text = fs::read_to_string(&file)?;
        let kept: String = text.lines().filter(|l| parse_line(l).is_some_and(|r| now - r.at <= 35 * DAY)).map(|l| format!("{l}\n")).collect();
        write_private(&file, kept.as_bytes())?;
    }
    let mut lines = String::new();
    for r in readings {
        lines += &serde_json::to_string(r).map_err(|e| Error::new("io", e))?;
        lines.push('\n');
    }
    Ok(crate::profile::private_options().append(true).create(true).open(&file)?.write_all(lines.as_bytes())?)
}

/// The most recent reading of each period.
pub fn last(paths: &Paths, id: &str) -> Vec<Reading> {
    let text = fs::read_to_string(paths.usage(id)).unwrap_or_default();
    let latest = |w| text.lines().rev().take(50).filter_map(parse_line).find(|r| r.window == w);
    [Window::FiveHour, Window::SevenDay, Window::Month].into_iter().filter_map(latest).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const AT: i64 = 1_796_757_641; // 2026-12-08T19:20:41Z
    fn ts(s: &str) -> i64 {
        parse_time(s).unwrap()
    }
    fn usage_response() -> serde_json::Value {
        let line: serde_json::Value = serde_json::from_str(include_str!("testdata/get_usage.json")).unwrap();
        line["response"]["response"].clone()
    }
    fn reading(window: Window, used: Option<f64>, resets_at: i64, at: i64) -> Reading {
        Reading { window, used_pct: used, resets_at: Some(resets_at), used_usd: None, limit_usd: None, at }
    }

    #[test]
    fn claude_reading_from_real_response() {
        let Fetched::Ok(r) = parse_claude(&usage_response(), AT) else { panic!() };
        assert_eq!(r.len(), 2);
        assert_eq!((r[0].window, r[0].used_pct, r[0].resets_at, r[0].at), (Window::FiveHour, Some(14.), Some(ts("2026-12-08T22:40:00Z")), AT));
        assert_eq!((r[1].window, r[1].used_pct), (Window::SevenDay, Some(62.7)));
    }

    #[test]
    fn claude_not_signed_in() {
        let j = json!({"subscription_type": null, "rate_limits_available": false, "rate_limits": null});
        assert_eq!(parse_claude(&j, AT), Fetched::LoginNeeded);
    }

    #[test]
    fn claude_without_limits_field() {
        assert_eq!(parse_claude(&json!({}), AT), Fetched::Unavailable("no_limits".into()));
        let j = json!({"subscription_type": "pro", "rate_limits_available": true, "rate_limits": {"seven_day_opus": null}});
        assert_eq!(parse_claude(&j, AT), Fetched::Unavailable("no_limits".into()));
    }

    #[test]
    fn claude_window_already_reset() {
        let Fetched::Ok(r) = parse_claude(&usage_response(), ts("2026-12-08T22:30:00Z")) else { panic!() };
        assert_eq!(r.iter().map(|r| r.window).collect::<Vec<_>>(), [Window::FiveHour]);
    }

    #[test]
    fn gateway_page() {
        let j = json!({"results": [{"metrics": {"spend": 10.5}}, {"metrics": {"spend": 4.3}}], "metadata": {"has_more": false}});
        let p = parse_gateway_page(&j, 1).unwrap();
        assert!((p.spend - 14.8).abs() < 1e-9 && !p.more);
    }

    #[test]
    fn gateway_page_more() {
        let j = json!({"results": [], "metadata": {"total_pages": 3}});
        assert!(parse_gateway_page(&j, 1).unwrap().more);
        assert!(!parse_gateway_page(&j, 3).unwrap().more);
        assert!(parse_gateway_page(&json!({"results": [], "metadata": {"has_more": true}}), 1).unwrap().more);
    }

    #[test]
    fn gateway_page_invalid() {
        for j in [json!({}), json!({"results": []}), json!({"results": [], "metadata": {}}), json!({"results": [{"metrics": {}}]}), json!({"results": [{"metrics": {"spend": "3"}}]}), json!({"results": {}})] {
            assert!(parse_gateway_page(&j, 1).is_none(), "{j}");
        }
    }

    #[test]
    fn month_reading_budget() {
        let r = month_reading(14.81, Some(300.), AT);
        assert_eq!((r.window, r.used_pct, r.used_usd, r.limit_usd, r.at), (Window::Month, Some(4.94), Some(14.81), Some(300.), AT));
        let resets = r.resets_at.unwrap();
        assert!(resets > AT && resets - AT < 32 * 86400);
    }

    #[test]
    fn month_reading_without_budget() {
        let r = month_reading(14.81, None, AT);
        assert_eq!((r.used_pct, r.used_usd, r.limit_usd), (None, Some(14.81), None));
        assert_eq!(pace(&r, AT), None);
    }

    #[test]
    fn state_fresh_stale_unavailable() {
        let now = AT;
        assert_eq!(gauge_state(&reading(Window::FiveHour, Some(10.), now + 3600, now - 60), now), GaugeState::Fresh);
        assert_eq!(gauge_state(&reading(Window::FiveHour, Some(10.), now + 3600, now - 16 * 60), now), GaugeState::Stale);
        assert_eq!(gauge_state(&reading(Window::FiveHour, Some(10.), now, now - 60), now), GaugeState::Unavailable);
    }

    #[test]
    fn pace_ahead_and_behind() {
        let now = AT;
        let resets = now + 150 * 60;
        assert_eq!(pace(&reading(Window::FiveHour, Some(30.), resets, now), now), Some(20.));
        assert_eq!(pace(&reading(Window::FiveHour, Some(70.), resets, now), now), Some(-20.));
    }

    #[test]
    fn dates() {
        let z = ts("2026-12-08T22:40:00Z");
        assert_eq!(ts("2026-12-08T22:40:00.923837+00:00"), z);
        assert_eq!(ts("2026-12-08T23:40:00+01:00"), z);
        assert!(parse_time("demain").is_none());
        let january = chrono::Local.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).unwrap().timestamp();
        assert_eq!(Window::Month.minutes(january), 31 * 24 * 60);
    }

    #[test]
    fn history_appends_and_prunes() {
        let d = tempfile::tempdir().unwrap();
        let p = crate::profile::testing::paths(d.path());
        assert!(last(&p, "pro").is_empty());
        let old = reading(Window::SevenDay, Some(1.), AT, AT - 37 * 86400);
        append(&p, "pro", &[old]).unwrap();
        let first = [reading(Window::FiveHour, Some(10.), AT + 60, AT - 300), reading(Window::SevenDay, Some(20.), AT + 60, AT - 300)];
        append(&p, "pro", &first).unwrap();
        let mut now = reading(Window::FiveHour, None, AT + 60, AT);
        now.used_usd = Some(1.5);
        append(&p, "pro", std::slice::from_ref(&now)).unwrap();
        assert_eq!(last(&p, "pro"), [now, first[1].clone()]);
        let text = std::fs::read_to_string(p.usage("pro")).unwrap();
        assert_eq!(text.lines().count(), 3, "{text}");
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(p.usage("pro")).unwrap().permissions()) & 0o777, 0o600);
    }

    #[test]
    fn latest_keeps_numbers_through_a_failure() {
        let Fetched::Ok(readings) = parse_claude(&usage_response(), AT) else { panic!() };
        let mut x = Latest::default();
        assert_eq!(x.view(AT).problem.as_deref(), Some("loading"));
        x.update(Fetched::Unavailable("timeout".into()));
        assert_eq!((x.view(AT).problem.as_deref(), x.view(AT).gauges.len()), (Some("timeout"), 0));
        x.update(Fetched::Ok(readings));
        let v = x.view(AT);
        assert_eq!((v.problem, v.gauges.iter().map(|g| g.remaining_pct.unwrap().round()).collect::<Vec<_>>()), (None, vec![86., 37.]));
        // No network: the last numbers stay, and grow old.
        x.update(Fetched::Unavailable("timeout".into()));
        assert_eq!(x.view(AT + 16 * 60).gauges[0].state, GaugeState::Stale);
        // Signed out: they may belong to another account.
        x.update(Fetched::LoginNeeded);
        assert_eq!((x.view(AT).problem.as_deref(), x.view(AT).gauges.len()), (Some("login"), 0));
    }

    #[test]
    fn gauge_amounts() {
        let of = |spend, budget| {
            let mut x = Latest::default();
            x.update(Fetched::Ok(vec![month_reading(spend, budget, AT)]));
            let g = x.view(AT).gauges.remove(0);
            (g.remaining_pct, g.remaining_usd, g.used_usd)
        };
        assert_eq!(of(60., Some(300.)), (Some(80.), Some(240.), Some(60.)));
        assert_eq!(of(400., Some(300.)), (Some(0.), Some(0.), Some(400.)));
        assert_eq!(of(60., None), (None, None, Some(60.)));
    }

    #[test]
    fn menu_bar_percent() {
        let Fetched::Ok(readings) = parse_claude(&usage_response(), AT) else { panic!() };
        let mut x = Latest::default();
        x.update(Fetched::Ok(readings));
        assert_eq!(x.percent(Window::SevenDay, AT), Some(37));
        assert_eq!(x.percent(Window::SevenDay, AT + 16 * 60), None);
        assert_eq!(x.percent(Window::SevenDay, ts("2026-12-09T00:00:00Z")), None);
        assert_eq!(x.percent(Window::Month, AT), None);
    }

    #[test]
    fn idle_window_has_no_reset_time() {
        let j = json!({"subscription_type": "max", "rate_limits_available": true, "rate_limits": {"five_hour": {"utilization": 0, "resets_at": null}}});
        let mut x = Latest::default();
        x.update(parse_claude(&j, AT));
        let g = x.view(AT).gauges.remove(0);
        assert_eq!((g.window, g.state, g.remaining_pct, g.resets_at, g.pace), (Window::FiveHour, GaugeState::Fresh, Some(100.), None, None));
        assert_eq!(x.view(AT + 16 * 60).gauges[0].state, GaugeState::Stale);
        // An unreadable date is not "no date".
        let j = json!({"rate_limits": {"five_hour": {"utilization": 50, "resets_at": "soon"}}});
        assert_eq!(parse_claude(&j, AT), Fetched::Unavailable("no_limits".into()));
    }
}
