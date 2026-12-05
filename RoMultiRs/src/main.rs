#![windows_subsystem = "windows"]

mod api;
mod bypass;
mod dpapi;
mod http;
mod launcher;
mod sound;
mod store;
mod themes;
mod tracking;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use slint::{Color, ModelRc, VecModel};

slint::include_modules!();

struct Core {
    accounts: Vec<store::AccountEntry>,
    settings: store::LauncherSettings,
    running: HashMap<i64, u32>,
    sessions: HashMap<i64, Instant>,
    session_place: HashMap<i64, i64>,
    launching: HashMap<i64, Instant>,
    logs: Vec<String>,
    group_edit_id: i64,
    group_members: HashSet<i64>,
    edit_id: i64,
    edit_group_sel: i64,
    edit_group_list: Vec<i64>,
    last_track: Instant,
    last_nudge: Instant,
    last_play_save: Instant,
}

struct SendRc<T>(T);
unsafe impl<T> Send for SendRc<T> {}
impl<T: Clone> Clone for SendRc<T> {
    fn clone(&self) -> Self {
        SendRc(self.0.clone())
    }
}
impl<T> std::ops::Deref for SendRc<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}
type CoreRc = SendRc<Rc<RefCell<Core>>>;

const HUES: [(u8, u8, u8); 6] = [
    (0x9F, 0xD0, 0xF2),
    (0x4F, 0xE0, 0xAC),
    (0xFF, 0xC4, 0x6B),
    (0xFF, 0x8A, 0x70),
    (0xC9, 0xA6, 0xFF),
    (0x5C, 0xE8, 0xD5),
];

fn hex(s: &str) -> Color {
    let s = s.trim_start_matches('#');
    let v = u32::from_str_radix(s, 16).unwrap_or(0xFF00FF);
    if s.len() == 8 {
        Color::from_argb_encoded(((v & 0xFF) << 24) | (v >> 8))
    } else {
        Color::from_rgb_u8(((v >> 16) & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, (v & 0xFF) as u8)
    }
}

fn log(core: &mut Core, msg: impl Into<String>) {
    core.logs.insert(0, msg.into());
    core.logs.truncate(400);
}

fn format_secs(s: i64) -> String {
    if s < 60 {
        "<1m".into()
    } else if s < 3600 {
        format!("{}m", s / 60)
    } else {
        format!("{}h {:02}m", s / 3600, (s % 3600) / 60)
    }
}

fn apply_theme(theme: &Theme, id: &str) {
    let c = &themes::find(id).c;
    theme.set_bg_a(hex(c[0]));
    theme.set_bg_b(hex(c[1]));
    theme.set_bg_c(hex(c[2]));
    theme.set_sidebar(hex(c[3]));
    theme.set_card(hex(c[4]));
    theme.set_card_hi(hex(c[5]));
    theme.set_card_hover(hex(c[6]));
    theme.set_field(hex(c[7]));
    theme.set_field_border(hex(c[8]));
    theme.set_stroke(hex(c[9]));
    theme.set_stroke_hi(hex(c[10]));
    theme.set_text(hex(c[11]));
    theme.set_dim(hex(c[12]));
    theme.set_accent(hex(c[13]));
    theme.set_accent2(hex(c[14]));
    theme.set_glow(hex(c[15]));
    theme.set_danger(hex(c[16]));
    theme.set_success(hex(c[17]));
    theme.set_pill(hex(c[18]));
    theme.set_blob_a(hex(c[19]));
    theme.set_blob_b(hex(c[20]));
    theme.set_on_accent(hex(c[21]));
}

fn push_theme_rows(app: &AppWindow, current: &str) {
    let current = themes::find(current).id;
    let rows: Vec<ThemeRow> = themes::ALL
        .iter()
        .map(|t| ThemeRow {
            id: t.id.into(),
            name: t.name.into(),
            c1: hex(t.c[0]),
            c2: hex(t.c[1]),
            c3: hex(t.c[2]),
            acc: hex(t.c[13]),
            selected: t.id == current,
        })
        .collect();
    app.set_theme_rows(ModelRc::from(Rc::new(VecModel::from(rows))));
}

const SCALE_STEPS: [i64; 12] = [
    3_600, 7_200, 18_000, 36_000, 90_000, 180_000, 360_000, 900_000, 1_800_000, 3_600_000,
    7_200_000, 18_000_000,
];

fn account_title(a: &store::AccountEntry) -> String {
    if let Some(n) = &a.nickname {
        if !n.trim().is_empty() {
            return n.trim().to_string();
        }
    }
    if !a.display_name.trim().is_empty() {
        return a.display_name.clone();
    }
    a.user_name.clone()
}

fn live_seconds(core: &Core, uid: i64) -> i64 {
    core.sessions
        .get(&uid)
        .map(|t| t.elapsed().as_secs() as i64)
        .unwrap_or(0)
}

fn total_play(core: &Core, a: &store::AccountEntry) -> i64 {
    a.play_seconds + live_seconds(core, a.user_id)
}

fn group_name(core: &Core, gid: i64) -> String {
    core.settings
        .groups
        .iter()
        .find(|g| g.id == gid)
        .map(|g| g.name.clone())
        .unwrap_or_default()
}

fn push_model(app: &AppWindow, core: &Core) {
    let search = app.get_search_query().to_lowercase();
    let filter = app.get_filter_mode();
    let tiles: Vec<AccountTile> = core
        .accounts
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            if filter == 1 && !core.running.contains_key(&a.user_id) {
                return false;
            }
            if filter == 2 && core.running.contains_key(&a.user_id) {
                return false;
            }
            if search.is_empty() {
                return true;
            }
            let title = account_title(a).to_lowercase();
            title.contains(&search) || a.user_name.to_lowercase().contains(&search)
        })
        .map(|(i, a)| {
            let (r, g, b) = HUES[i % HUES.len()];
            let state = if core.launching.contains_key(&a.user_id) {
                1
            } else if core.running.contains_key(&a.user_id) {
                2
            } else {
                0
            };
            let status = match state {
                1 => "starting…",
                2 => "running",
                _ => "ready",
            };
            let title = account_title(a);
            let initial: String = title.chars().next().unwrap_or('?').to_uppercase().collect();
            let avatar_file = store::avatar_path(a.user_id);
            let has_avatar = avatar_file.is_file();
            let avatar = if has_avatar {
                slint::Image::load_from_path(&avatar_file).unwrap_or_default()
            } else {
                slint::Image::default()
            };
            let play_secs = total_play(core, a);
            let play = if play_secs >= 60 {
                format_secs(play_secs)
            } else {
                String::new()
            };
            AccountTile {
                id: a.user_id.to_string().into(),
                title: title.into(),
                uname: format!("@{}", a.user_name).into(),
                target: a.target.clone().unwrap_or_default().into(),
                status: status.into(),
                state,
                hue: Color::from_rgb_u8(r, g, b),
                has_avatar,
                avatar,
                initial: initial.into(),
                play: play.into(),
                group: group_name(core, a.group_id).into(),
            }
        })
        .collect();
    app.set_accounts(ModelRc::from(Rc::new(VecModel::from(tiles))));

    let groups: Vec<GroupTile> = core
        .settings
        .groups
        .iter()
        .map(|g| {
            let members: Vec<&store::AccountEntry> = core
                .accounts
                .iter()
                .filter(|a| a.group_id == g.id)
                .collect();
            let running = members
                .iter()
                .filter(|a| core.running.contains_key(&a.user_id))
                .count();
            let play_secs: i64 = members.iter().map(|a| total_play(core, a)).sum();
            GroupTile {
                id: g.id.to_string().into(),
                name: g.name.clone().into(),
                tag: g.tag.clone().into(),
                has_tag: !g.tag.trim().is_empty(),
                members: members.len() as i32,
                running: running as i32,
                play: if play_secs >= 60 { format_secs(play_secs).into() } else { String::new().into() },
                shared: g.shared_target.clone().into(),
            }
        })
        .collect();
    app.set_groups(ModelRc::from(Rc::new(VecModel::from(groups))));

    let games: Vec<GameTile> = core
        .settings
        .games
        .iter()
        .enumerate()
        .map(|(i, g)| GameTile {
            idx: i as i32,
            name: g.name.clone().into(),
            place: g.place_id.to_string().into(),
        })
        .collect();
    app.set_games(ModelRc::from(Rc::new(VecModel::from(games))));

    let deck: Vec<DeckTile> = core
        .accounts
        .iter()
        .filter(|a| core.running.contains_key(&a.user_id) || core.launching.contains_key(&a.user_id))
        .enumerate()
        .map(|(i, a)| {
            let (r, g, b) = HUES[i % HUES.len()];
            let title = account_title(a);
            DeckTile {
                title: title.clone().into(),
                initial: title.chars().next().unwrap_or('?').to_uppercase().collect::<String>().into(),
                hue: Color::from_rgb_u8(r, g, b),
                status: if core.running.contains_key(&a.user_id) { "running" } else { "starting…" }.into(),
            }
        })
        .collect();
    app.set_deck(ModelRc::from(Rc::new(VecModel::from(deck))));

    app.set_running_count(core.running.len() as i32);
    app.set_account_count(core.accounts.len() as i32);
    app.set_client_label(launcher::client_label(&core.settings.custom_client_dir).into());

    let total: i64 = core.accounts.iter().map(|a| total_play(core, a)).sum();
    let today_key = store::today_key();
    let today: i64 = core
        .accounts
        .iter()
        .map(|a| {
            a.day_seconds.get(&today_key).copied().unwrap_or(0) + live_seconds(core, a.user_id)
        })
        .sum();
    app.set_total_play(format!("total · {}", format_secs(total)).into());
    app.set_today_play(format!("today · {}", format_secs(today)).into());
    app.set_play_total(format_secs(total).into());
    app.set_play_today(format_secs(today).into());
    {
        let mut by_day: HashMap<&str, i64> = HashMap::new();
        for a in &core.accounts {
            for (k, v) in &a.day_seconds {
                *by_day.entry(k.as_str()).or_insert(0) += v;
            }
        }
        let best = by_day.values().copied().max().unwrap_or(0);
        app.set_play_best(if best >= 60 { format_secs(best).into() } else { "—".into() });
        let passed = SCALE_STEPS.iter().filter(|s| total >= **s).count();
        let (prev, next) = if passed == 0 {
            (0i64, SCALE_STEPS[0])
        } else if passed >= SCALE_STEPS.len() {
            (SCALE_STEPS[SCALE_STEPS.len() - 1], 0)
        } else {
            (SCALE_STEPS[passed - 1], SCALE_STEPS[passed])
        };
        let (frac, info, next_label) = if next == 0 {
            (1.0f32, format!("LVL {} / {}", SCALE_STEPS.len(), SCALE_STEPS.len()), "max level reached".to_string())
        } else {
            let within = ((total - prev) as f32 / (next - prev) as f32).clamp(0.0, 1.0);
            (
                (passed as f32 + within) / SCALE_STEPS.len() as f32,
                format!("LVL {} / {}", passed, SCALE_STEPS.len()),
                format!("next: {} · {} to go", format_secs(next), format_secs((next - total).max(0))),
            )
        };
        app.set_play_scale_frac(frac);
        app.set_play_scale_info(info.into());
        app.set_play_scale_next(next_label.into());
    }

    let mut day_rows: Vec<BarRow> = Vec::new();
    let mut max_day: i64 = 1;
    let mut day_data: Vec<(String, String, i64)> = Vec::new();
    for ago in (0..14).rev() {
        let (key, label) = api::date_key_label(ago);
        let secs: i64 = core
            .accounts
            .iter()
            .map(|a| {
                a.day_seconds.get(&key).copied().unwrap_or(0)
                    + if key == today_key { live_seconds(core, a.user_id) } else { 0 }
            })
            .sum();
        max_day = max_day.max(secs);
        day_data.push((label, format_secs(secs), secs));
    }
    for (label, txt, secs) in day_data {
        day_rows.push(BarRow {
            label: label.into(),
            value: txt.into(),
            frac: (secs as f32 / max_day as f32).max(if secs > 0 { 0.02 } else { 0.0 }),
        });
    }
    app.set_day_bars(ModelRc::from(Rc::new(VecModel::from(day_rows))));

    let mut acc_pairs: Vec<(String, i64)> = core
        .accounts
        .iter()
        .map(|a| (account_title(a), total_play(core, a)))
        .collect();
    acc_pairs.sort_by_key(|(_, s)| -(*s));
    acc_pairs.truncate(8);
    let max_acc = acc_pairs.iter().map(|(_, s)| *s).max().unwrap_or(1).max(1);
    let acc_model: Vec<BarRow> = acc_pairs
        .into_iter()
        .map(|(n, s)| BarRow {
            label: n.into(),
            value: format_secs(s).into(),
            frac: (s as f32 / max_acc as f32).max(if s > 0 { 0.02 } else { 0.0 }),
        })
        .collect();
    app.set_account_bars(ModelRc::from(Rc::new(VecModel::from(acc_model))));

    let logs: Vec<slint::SharedString> = core.logs.iter().map(|l| l.clone().into()).collect();
    app.set_logs(ModelRc::from(Rc::new(VecModel::from(logs))));
}

fn push_members(app: &AppWindow, core: &Core) {
    let rows: Vec<MemberRow> = core
        .accounts
        .iter()
        .map(|a| {
            let title = account_title(a);
            MemberRow {
                id: a.user_id.to_string().into(),
                title: format!("{}   @{}", title, a.user_name).into(),
                checked: core.group_members.contains(&a.user_id),
            }
        })
        .collect();
    app.set_members(ModelRc::from(Rc::new(VecModel::from(rows))));
}

fn queue_avatar(weak: slint::Weak<AppWindow>, core: CoreRc, user_id: i64) {
    std::thread::spawn(move || {
        let file = store::avatar_path(user_id);
        if file.is_file() {
            return;
        }
        let Some(url) = api::get_avatar_url(user_id) else { return };
        let Some(bytes) = api::fetch_image(&url) else { return };
        if let Some(parent) = file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::write(&file, bytes).is_err() {
            return;
        }
        // The Rc<RefCell<Core>> state is owned by the event-loop thread, so all
        // borrows and saves happen inside the event-loop closure below — never
        // directly on this worker thread.
        let _ = slint::invoke_from_event_loop(move || {
            let mut c = core.borrow_mut();
            if let Some(acc) = c.accounts.iter_mut().find(|a| a.user_id == user_id) {
                acc.avatar_url = Some(url);
            }
            let _ = store::save_accounts(&c.accounts);
            drop(c);
            if let Some(app) = weak.upgrade() {
                push_model(&app, &core.borrow());
            }
        });
    });
}

fn refresh(app: &AppWindow, core: &CoreRc) {
    push_model(app, &core.borrow());
}

struct LaunchOutcome {
    pid: u32,
    info: String,
    place: Option<i64>,
}

fn launch_one_sync(cookie_blob: &str, target: &str, custom_dir: &str) -> Result<LaunchOutcome, String> {
    let cookie = dpapi::unprotect(cookie_blob).map_err(|e| format!("cookie blob: {e}"))?;
    let ticket = api::get_auth_ticket(&cookie).map_err(|e| e.to_string())?;
    let closed = launcher::close_client_singletons();
    let btid = api::new_browser_tracker_id();
    let parsed = api::parse_target(target);
    let uri = match parsed.place_id {
        Some(_) => api::build_play_uri(&ticket, &parsed, &btid),
        None => api::build_app_uri(&ticket, &btid),
    };
    let (pid, exe) = launcher::start_client(&uri, custom_dir)?;
    Ok(LaunchOutcome {
        pid,
        info: format!("{} · closed {closed} handle(s)", exe.display()),
        place: parsed.place_id,
    })
}

fn do_launch(core: CoreRc, weak: slint::Weak<AppWindow>, uid: i64, forced_target: Option<String>) {
    let Some((cookie_blob, target, name, custom)) = ({
        let c = core.borrow();
        if c.running.contains_key(&uid) || c.launching.contains_key(&uid) {
            None
        } else {
            c.accounts.iter().find(|a| a.user_id == uid).map(|acc| {
                let eff = forced_target
                    .clone()
                    .filter(|t| !t.trim().is_empty())
                    .or_else(|| acc.target.clone())
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| c.settings.last_place_input.clone());
                (
                    acc.cookie_blob.clone(),
                    eff,
                    account_title(acc),
                    c.settings.custom_client_dir.clone(),
                )
            })
        }
    }) else {
        return;
    };
    {
        let mut c = core.borrow_mut();
        c.launching.insert(uid, Instant::now());
        log(&mut c, format!("launch {name}: requesting auth ticket…"));
    }
    if let Some(app) = weak.upgrade() {
        refresh(&app, &core);
    }
    let core2 = core.clone();
    let weak2 = weak.clone();
    std::thread::spawn(move || {
        let result = launch_one_sync(&cookie_blob, &target, &custom);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(app) = weak2.upgrade() else { return };
            let mut c = core2.borrow_mut();
            match result {
                Ok(out) => {
                    c.launching.remove(&uid);

                    let account_still_exists = c.accounts
                        .iter()
                        .any(|account| account.user_id == uid);

                    if account_still_exists {
                        c.running.insert(uid, out.pid);
                        c.sessions.insert(uid, Instant::now());

                        if let Some(place) = out.place {
                            c.session_place.insert(uid, place);
                        }

                        log(
                            &mut c,
                            format!(
                                "spawned {name} · pid {} · {}",
                                out.pid, out.info
                            ),
                        );
                        sound::play(sound::Sfx::Launch);
                    } else {
                        let _ = launcher::kill_process(out.pid);
                        log(
                            &mut c,
                            format!(
                                "launch {name}: account was removed; spawned client stopped"
                            ),
                        );
                    }
                }
                Err(e) => {
                    c.launching.remove(&uid);
                    log(&mut c, format!("warn {name}: {e}"));
                    sound::play(sound::Sfx::Error);
                }
            }
            drop(c);
            refresh(&app, &core2);
        });
    });
}

fn launch_many(core: CoreRc, weak: slint::Weak<AppWindow>, uids: Vec<i64>, forced: Option<String>) {
    if uids.is_empty() {
        return;
    }
    {
        let mut c = core.borrow_mut();
        log(&mut c, format!("launching {} account(s) with stagger…", uids.len()));
    }
    if let Some(app) = weak.upgrade() {
        refresh(&app, &core);
    }
    // Slint timers fire on the event-loop thread, so the staggered launches
    // clone/borrow Core only on that thread — no cross-thread Rc operations.
    for (i, uid) in uids.into_iter().enumerate() {
        let core_i = core.clone();
        let weak_i = weak.clone();
        let forced_i = forced.clone();
        slint::Timer::single_shot(Duration::from_millis(1400 * i as u64), move || {
            do_launch(core_i, weak_i, uid, forced_i);
        });
    }
}

fn end_session(core: &mut Core, uid: i64) {
    if let Some(start) = core.sessions.remove(&uid) {
        let secs = start.elapsed().as_secs() as i64;
        if secs > 0 {
            if let Some(acc) = core.accounts.iter_mut().find(|a| a.user_id == uid) {
                acc.play_seconds += secs;
                *acc.day_seconds.entry(store::today_key()).or_insert(0) += secs;
                if let Some(place) = core.session_place.remove(&uid) {
                    *acc.place_seconds.entry(place).or_insert(0) += secs;
                }
                if acc.day_seconds.len() > 40 {
                    let mut keys: Vec<String> = acc.day_seconds.keys().cloned().collect();
                    keys.sort();
                    for k in keys.into_iter().take(acc.day_seconds.len() - 40) {
                        acc.day_seconds.remove(&k);
                    }
                }
            }
            let _ = store::save_accounts(&core.accounts);
        }
    }
}

fn kill_account(core: &mut Core, uid: i64) -> bool {
    if let Some(pid) = core.running.remove(&uid) {
        end_session(core, uid);
        let _ = launcher::kill_process(pid);
        return true;
    }
    false
}

fn main() -> Result<(), slint::PlatformError> {
    let tracking_busy = Arc::new(AtomicBool::new(false));
    let core = SendRc(Rc::new(RefCell::new(Core {
        accounts: store::load_accounts(),
        settings: store::load_settings(),
        running: HashMap::new(),
        sessions: HashMap::new(),
        session_place: HashMap::new(),
        launching: HashMap::new(),
        logs: Vec::new(),
        group_edit_id: 0,
        group_members: HashSet::new(),
        edit_id: 0,
        edit_group_sel: 0,
        edit_group_list: Vec::new(),
        last_track: Instant::now(),
        last_nudge: Instant::now(),
        last_play_save: Instant::now(),
    })));

    let app = AppWindow::new()?;

    // --- custom frameless title bar: window controls + drag ---
    app.on_drag_window({
        let weak = app.as_weak();
        move || {
            let Some(app) = weak.upgrade() else { return };
            let Some(hwnd) = window_hwnd(&app.window()) else { return };
            // Native modal move loop: release our capture and forward the press
            // to the non-client caption area so Windows drags the window.
            unsafe {
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    SendMessageW, HTCAPTION, WM_NCLBUTTONDOWN,
                };
                ReleaseCapture();
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
            }
        }
    });
    app.on_minimize_requested({
        let weak = app.as_weak();
        move || {
            if let Some(app) = weak.upgrade() {
                app.window().set_minimized(true);
            }
        }
    });
    app.on_maximize_requested({
        let weak = app.as_weak();
        move || {
            if let Some(app) = weak.upgrade() {
                let window = app.window();
                let target = !window.is_maximized();
                window.set_maximized(target);
                app.set_win_maximized(target);
            }
        }
    });
    app.on_close_requested({
        let weak = app.as_weak();
        move || {
            if let Some(app) = weak.upgrade() {
                // Hiding the only window ends the event loop, so the regular
                // shutdown path (sessions saved) still runs.
                let _ = app.window().hide();
            }
        }
    });

    let singleton_label = launcher::hold_singletons();
    {
        let mut c = core.borrow_mut();
        log(&mut c, format!("RoMulti (rust) started · {singleton_label}"));
        if !c.settings.custom_client_dir.trim().is_empty()
            && launcher::resolve_client_in_path(&c.settings.custom_client_dir).is_none()
        {
            log(&mut c, "warn: custom client path has no RobloxPlayerBeta.exe — auto-detect will be used".to_string());
        }
        sound::configure(c.settings.sound_pack, c.settings.sound_enabled);
    }
    let theme_id = themes::find(&core.borrow().settings.theme_id).id.to_string();
    apply_theme(&app.global::<Theme>(), &theme_id);
    app.set_theme_id(theme_id.clone().into());
    push_theme_rows(&app, &theme_id);
    app.set_singleton_label(singleton_label.into());
    app.set_custom_path(core.borrow().settings.custom_client_dir.clone().into());
    app.set_fallback_game(core.borrow().settings.last_place_input.clone().into());
    app.set_sound_enabled(core.borrow().settings.sound_enabled);
    app.set_sound_pack(core.borrow().settings.sound_pack as i32);
    app.set_anti_afk(core.borrow().settings.anti_afk);
    app.set_tracking_enabled(core.borrow().settings.tracking_enabled);
    app.set_tracking_minutes(core.borrow().settings.tracking_minutes.to_string().into());
    app.set_discord_webhook(core.borrow().settings.discord_webhook.clone().into());
    app.set_bypass_profile_name(bypass::profile(core.borrow().settings.bypass_profile).name.into());
    app.set_bypass_status(bypass_status_text().into());
    push_model(&app, &core.borrow());
    {
        let ids: Vec<i64> = core.borrow().accounts.iter().map(|a| a.user_id).collect();
        for uid in ids {
            queue_avatar(app.as_weak(), core.clone(), uid);
        }
    }
    if core.borrow().settings.auto_start_bypass && bypass::find_exe().is_some() && !bypass::is_running() {
        let core2 = core.clone();
        let weak2 = app.as_weak();
        let profile_id = core.borrow().settings.bypass_profile;
        std::thread::spawn(move || {
            let r = bypass::start(profile_id);
            let _ = slint::invoke_from_event_loop(move || {
                let Some(app) = weak2.upgrade() else { return };
                let mut c = core2.borrow_mut();
                match r {
                    Ok(()) => log(&mut c, "bypass auto-started".to_string()),
                    Err(e) => log(&mut c, format!("warn: bypass autostart: {e}")),
                }
                drop(c);
                refresh(&app, &core2);
            });
        });
    }

    app.on_nav_clicked(|| {
        sound::play(sound::Sfx::Click);
    });

    app.on_refresh_list({
        let core = core.clone();
        let weak = app.as_weak();
        move || {
            if let Some(app) = weak.upgrade() {
                push_model(&app, &core.borrow());
            }
        }
    });

    app.on_fallback_changed({
        let core = core.clone();
        let weak = app.as_weak();
        move || {
            let Some(app) = weak.upgrade() else { return };
            let text = app.get_fallback_game().to_string();
            let mut c = core.borrow_mut();
            c.settings.last_place_input = text;
            let _ = store::save_settings(&c.settings);
        }
    });

    app.on_launch_account({
        let core = core.clone();
        let weak = app.as_weak();
        move |id| {
            let Ok(uid) = id.parse::<i64>() else { return };
            do_launch(core.clone(), weak.clone(), uid, None);
        }
    });

    app.on_launch_all({
        let core = core.clone();
        let weak = app.as_weak();
        move || {
            let uids: Vec<i64> = {
                let c = core.borrow();
                c.accounts
                    .iter()
                    .filter(|a| !c.running.contains_key(&a.user_id) && !c.launching.contains_key(&a.user_id))
                    .map(|a| a.user_id)
                    .collect()
            };
            launch_many(core.clone(), weak.clone(), uids, None);
        }
    });

    app.on_kill_account({
        let core = core.clone();
        let weak = app.as_weak();
        move |id| {
            let Ok(uid) = id.parse::<i64>() else { return };
            let mut c = core.borrow_mut();
            let name = c
                .accounts
                .iter()
                .find(|a| a.user_id == uid)
                .map(account_title)
                .unwrap_or_else(|| uid.to_string());
            if kill_account(&mut c, uid) {
                log(&mut c, format!("stop {name}: killed"));
                sound::play(sound::Sfx::Stop);
            }
            drop(c);
            if let Some(app) = weak.upgrade() {
                refresh(&app, &core);
            }
        }
    });

    app.on_kill_all({
        let core = core.clone();
        let weak = app.as_weak();
        move || {
            let mut c = core.borrow_mut();
            let uids: Vec<i64> = c.running.keys().copied().collect();
            for uid in uids {
                kill_account(&mut c, uid);
            }
            let mut stray = 0;
            for pid in launcher::roblox_player_pids() {
                if c.running.values().all(|p| *p != pid) {
                    if launcher::kill_process(pid) {
                        stray += 1;
                    }
                }
            }
            c.running.clear();
            log(&mut c, format!("close roblox: done ({stray} stray)"));
            sound::play(sound::Sfx::Stop);
            drop(c);
            if let Some(app) = weak.upgrade() {
                refresh(&app, &core);
            }
        }
    });

    app.on_remove_account({
        let core = core.clone();
        let weak = app.as_weak();
        move |id| {
            let Ok(uid) = id.parse::<i64>() else { return };
            let mut c = core.borrow_mut();
            let name = c
                .accounts
                .iter()
                .find(|a| a.user_id == uid)
                .map(account_title)
                .unwrap_or_else(|| uid.to_string());
            kill_account(&mut c, uid);
            c.launching.remove(&uid);
            c.accounts.retain(|a| a.user_id != uid);
            let _ = std::fs::remove_file(store::avatar_path(uid));
            match store::save_accounts(&c.accounts) {
                Ok(()) => log(&mut c, format!("removed {name}")),
                Err(e) => log(&mut c, format!("warn: {e}")),
            }
            sound::play(sound::Sfx::Remove);
            drop(c);
            if let Some(app) = weak.upgrade() {
                refresh(&app, &core);
            }
        }
    });

    app.on_open_edit({
        let core = core.clone();
        let weak = app.as_weak();
        move |id| {
            let Ok(uid) = id.parse::<i64>() else { return };
            let Some(app) = weak.upgrade() else { return };
            let mut c = core.borrow_mut();
            let Some(acc) = c.accounts.iter().find(|a| a.user_id == uid).cloned() else { return };
            c.edit_id = uid;
            c.edit_group_list = std::iter::once(0)
                .chain(c.settings.groups.iter().map(|g| g.id))
                .collect();
            c.edit_group_sel = acc.group_id;
            app.set_edit_id(id.clone());
            app.set_edit_nick(acc.nickname.clone().unwrap_or_default().into());
            app.set_edit_target(acc.target.clone().unwrap_or_default().into());
            let label = if acc.group_id == 0 { "group: none".to_string() } else { format!("group: {}", group_name(&c, acc.group_id)) };
            app.set_edit_group_label(label.into());
            app.set_edit_open(true);
        }
    });

    app.on_edit_group_cycle({
        let core = core.clone();
        let weak = app.as_weak();
        move || {
            let Some(app) = weak.upgrade() else { return };
            let mut c = core.borrow_mut();
            if c.edit_group_list.is_empty() {
                return;
            }
            let pos = c
                .edit_group_list
                .iter()
                .position(|g| *g == c.edit_group_sel)
                .unwrap_or(0);
            let next = c.edit_group_list[(pos + 1) % c.edit_group_list.len()];
            c.edit_group_sel = next;
            let label = if next == 0 { "group: none".to_string() } else { format!("group: {}", group_name(&c, next)) };
            app.set_edit_group_label(label.into());
        }
    });

    app.on_confirm_edit({
        let core = core.clone();
        let weak = app.as_weak();
        move || {
            let Some(app) = weak.upgrade() else { return };
            let uid = app.get_edit_id().parse::<i64>().unwrap_or(0);
            let nick = app.get_edit_nick().to_string();
            let target = app.get_edit_target().to_string();
            let mut c = core.borrow_mut();
            let sel = c.edit_group_sel;
            if let Some(acc) = c.accounts.iter_mut().find(|a| a.user_id == uid) {
                acc.nickname = if nick.trim().is_empty() { None } else { Some(nick.trim().to_string()) };
                acc.target = if target.trim().is_empty() { None } else { Some(target.trim().to_string()) };
                acc.group_id = sel;
            }
            let _ = store::save_accounts(&c.accounts);
            log(&mut c, "✏ account updated".to_string());
            drop(c);
            app.set_edit_open(false);
            refresh(&app, &core);
        }
    });

    app.on_confirm_add({
        let core = core.clone();
        let weak = app.as_weak();
        move || {
            let Some(app) = weak.upgrade() else { return };
            let raw_cookie = app.get_add_cookie().to_string();
            let target = app.get_add_target().to_string();
            let cookie = api::extract_cookie(&raw_cookie);
            if cookie.len() < 20 {
                app.set_add_error("That doesn't look like a .ROBLOSECURITY cookie.".into());
                return;
            }
            app.set_add_busy(true);
            app.set_add_error("".into());
            let core2 = core.clone();
            let weak2 = weak.clone();
            std::thread::spawn(move || {
                let result = api::get_profile(&cookie).map_err(|e| e.to_string());
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(app) = weak2.upgrade() else { return };
                    match result {
                        Ok(profile) => {
                            let mut c = core2.borrow_mut();
                            if c.accounts.iter().any(|a| a.user_id == profile.user_id) {
                                app.set_add_busy(false);
                                app.set_add_error(format!("@{} is already on the list.", profile.name).into());
                                return;
                            }
                            let blob = match dpapi::protect(&cookie) {
                                Ok(b) => b,
                                Err(e) => {
                                    app.set_add_busy(false);
                                    app.set_add_error(e.into());
                                    return;
                                }
                            };
                            let mut entry = store::AccountEntry {
                                user_id: profile.user_id,
                                user_name: profile.name.clone(),
                                display_name: profile.display_name.clone(),
                                target: if target.trim().is_empty() { None } else { Some(target.trim().to_string()) },
                                cookie_blob: blob,
                                ..Default::default()
                            };
                            entry.extra.insert(
                                "AddedAtUtc".into(),
                                serde_json::Value::String(api::now_utc_iso()),
                            );
                            let uid = entry.user_id;
                            c.accounts.push(entry);
                            match store::save_accounts(&c.accounts) {
                                Ok(()) => log(&mut c, format!("added {} (@{})", profile.display_name, profile.name)),
                                Err(e) => log(&mut c, format!("warn: {e}")),
                            }
                            sound::play(sound::Sfx::Add);
                            drop(c);
                            app.set_add_busy(false);
                            app.set_add_error("".into());
                            app.set_add_cookie("".into());
                            app.set_add_target("".into());
                            app.set_add_open(false);
                            refresh(&app, &core2);
                            queue_avatar(app.as_weak(), core2.clone(), uid);
                        }
                        Err(e) => {
                            app.set_add_busy(false);
                            app.set_add_error(e.into());
                            sound::play(sound::Sfx::Error);
                        }
                    }
                });
            });
        }
    });

    app.on_open_group_editor({
        let core = core.clone();
        let weak = app.as_weak();
        move |id| {
            let Some(app) = weak.upgrade() else { return };
            let gid = id.parse::<i64>().unwrap_or(0);
            let mut c = core.borrow_mut();
            c.group_edit_id = gid;
            c.group_members = if gid == 0 {
                HashSet::new()
            } else {
                c.accounts.iter().filter(|a| a.group_id == gid).map(|a| a.user_id).collect()
            };
            let existing = if gid == 0 { None } else { c.settings.groups.iter().find(|g| g.id == gid).cloned() };
            app.set_group_name(existing.as_ref().map(|g| g.name.clone()).unwrap_or_default().into());
            app.set_group_tag(existing.as_ref().map(|g| g.tag.clone()).unwrap_or_default().into());
            app.set_group_target(existing.as_ref().map(|g| g.shared_target.clone()).unwrap_or_default().into());
            push_members(&app, &c);
            drop(c);
            app.set_group_open(true);
        }
    });

    app.on_toggle_member({
        let core = core.clone();
        let weak = app.as_weak();
        move |id| {
            let Ok(uid) = id.parse::<i64>() else { return };
            let mut c = core.borrow_mut();
            if !c.group_members.remove(&uid) {
                c.group_members.insert(uid);
            }
            if let Some(app) = weak.upgrade() {
                push_members(&app, &c);
            }
        }
    });

    app.on_save_group({
        let core = core.clone();
        let weak = app.as_weak();
        move || {
            let Some(app) = weak.upgrade() else { return };
            let name = app.get_group_name().to_string();
            let tag = app.get_group_tag().to_string();
            let target = app.get_group_target().to_string();
            let mut c = core.borrow_mut();
            let gid = if c.group_edit_id == 0 {
                api::now_millis() as i64
            } else {
                c.group_edit_id
            };
            let name = if name.trim().is_empty() { "Group".to_string() } else { name.trim().to_string() };
            if let Some(g) = c.settings.groups.iter_mut().find(|g| g.id == gid) {
                g.name = name.clone();
                g.tag = tag.trim().to_string();
                g.shared_target = target.trim().to_string();
            } else {
                c.settings.groups.push(store::AccountGroup {
                    id: gid,
                    name: name.clone(),
                    tag: tag.trim().to_string(),
                    shared_target: target.trim().to_string(),
                });
            }
            let members = c.group_members.clone();
            for acc in c.accounts.iter_mut() {
                if members.contains(&acc.user_id) {
                    acc.group_id = gid;
                } else if acc.group_id == gid {
                    acc.group_id = 0;
                }
            }
            let _ = store::save_settings(&c.settings);
            let _ = store::save_accounts(&c.accounts);
            log(&mut c, format!("group \"{name}\" saved ({} member(s))", members.len()));
            sound::play(sound::Sfx::Click);
            drop(c);
            app.set_group_open(false);
            refresh(&app, &core);
        }
    });

    app.on_delete_group({
        let core = core.clone();
        let weak = app.as_weak();
        move |id| {
            let Ok(gid) = id.parse::<i64>() else { return };
            let mut c = core.borrow_mut();
            c.settings.groups.retain(|g| g.id != gid);
            for acc in c.accounts.iter_mut() {
                if acc.group_id == gid {
                    acc.group_id = 0;
                }
            }
            let _ = store::save_settings(&c.settings);
            let _ = store::save_accounts(&c.accounts);
            log(&mut c, "group deleted".to_string());
            drop(c);
            if let Some(app) = weak.upgrade() {
                refresh(&app, &core);
            }
        }
    });

    app.on_launch_group({
        let core = core.clone();
        let weak = app.as_weak();
        move |id| {
            let Ok(gid) = id.parse::<i64>() else { return };
            let (uids, forced) = {
                let c = core.borrow();
                let shared = c
                    .settings
                    .groups
                    .iter()
                    .find(|g| g.id == gid)
                    .map(|g| g.shared_target.clone())
                    .filter(|s| !s.trim().is_empty());
                let uids: Vec<i64> = c
                    .accounts
                    .iter()
                    .filter(|a| {
                        a.group_id == gid
                            && !c.running.contains_key(&a.user_id)
                            && !c.launching.contains_key(&a.user_id)
                    })
                    .map(|a| a.user_id)
                    .collect();
                (uids, shared)
            };
            launch_many(core.clone(), weak.clone(), uids, forced);
        }
    });

    app.on_kill_group({
        let core = core.clone();
        let weak = app.as_weak();
        move |id| {
            let Ok(gid) = id.parse::<i64>() else { return };
            let mut c = core.borrow_mut();
            let uids: Vec<i64> = c
                .accounts
                .iter()
                .filter(|a| a.group_id == gid && c.running.contains_key(&a.user_id))
                .map(|a| a.user_id)
                .collect();
            for uid in uids {
                kill_account(&mut c, uid);
            }
            log(&mut c, "group stopped".to_string());
            sound::play(sound::Sfx::Stop);
            drop(c);
            if let Some(app) = weak.upgrade() {
                refresh(&app, &core);
            }
        }
    });

    app.on_confirm_game({
        let core = core.clone();
        let weak = app.as_weak();
        move || {
            let Some(app) = weak.upgrade() else { return };
            let name = app.get_game_name().to_string();
            let link = app.get_game_link().to_string();
            let parsed = api::parse_target(&link);
            let Some(place) = parsed.place_id else {
                app.set_game_error("Couldn't find a place id in that input.".into());
                return;
            };
            let name = if name.trim().is_empty() { format!("Place {place}") } else { name.trim().to_string() };
            let mut c = core.borrow_mut();
            c.settings.games.push(store::GamePreset { name: name.clone(), place_id: place });
            let _ = store::save_settings(&c.settings);
            log(&mut c, format!("game \"{name}\" saved ({place})"));
            sound::play(sound::Sfx::Add);
            drop(c);
            app.set_game_name("".into());
            app.set_game_link("".into());
            app.set_game_error("".into());
            app.set_game_open(false);
            refresh(&app, &core);
        }
    });

    app.on_use_game({
        let core = core.clone();
        let weak = app.as_weak();
        move |idx| {
            let Some(app) = weak.upgrade() else { return };
            let mut c = core.borrow_mut();
            let info = c.settings.games.get(idx as usize).map(|g| (g.name.clone(), g.place_id));
            if let Some((gname, place)) = info {
                c.settings.last_place_input = place.to_string();
                let _ = store::save_settings(&c.settings);
                log(&mut c, format!("fallback → {gname} ({place})"));
                app.set_fallback_game(place.to_string().into());
            }
            drop(c);
            refresh(&app, &core);
        }
    });

    app.on_launch_game({
        let core = core.clone();
        let weak = app.as_weak();
        move |idx| {
            let (uids, forced) = {
                let c = core.borrow();
                let Some(g) = c.settings.games.get(idx as usize) else { return };
                let uids: Vec<i64> = c
                    .accounts
                    .iter()
                    .filter(|a| !c.running.contains_key(&a.user_id) && !c.launching.contains_key(&a.user_id))
                    .map(|a| a.user_id)
                    .collect();
                (uids, g.place_id.to_string())
            };
            launch_many(core.clone(), weak.clone(), uids, Some(forced));
        }
    });

    app.on_delete_game({
        let core = core.clone();
        let weak = app.as_weak();
        move |idx| {
            let mut c = core.borrow_mut();
            if (idx as usize) < c.settings.games.len() {
                let g = c.settings.games.remove(idx as usize);
                let _ = store::save_settings(&c.settings);
                log(&mut c, format!("removed game \"{}\" deleted", g.name));
            }
            drop(c);
            if let Some(app) = weak.upgrade() {
                refresh(&app, &core);
            }
        }
    });

    app.on_choose_theme({
        let core = core.clone();
        let weak = app.as_weak();
        move |id| {
            let id = themes::find(&id).id.to_string();
            {
                let mut c = core.borrow_mut();
                c.settings.theme_id = id.clone();
                let _ = store::save_settings(&c.settings);
                log(&mut c, format!("theme → {id}"));
            }
            sound::play(sound::Sfx::Theme);
            if let Some(app) = weak.upgrade() {
                apply_theme(&app.global::<Theme>(), &id);
                app.set_theme_id(id.clone().into());
                push_theme_rows(&app, &id);
                refresh(&app, &core);
            }
        }
    });

    app.on_set_sound_enabled({
        let core = core.clone();
        move |on| {
            let mut c = core.borrow_mut();
            c.settings.sound_enabled = on;
            let _ = store::save_settings(&c.settings);
            sound::set_enabled(on);
        }
    });

    app.on_set_sound_pack({
        let core = core.clone();
        let weak = app.as_weak();
        move |pack| {
            {
                let mut c = core.borrow_mut();
                c.settings.sound_pack = pack as i64;
                let enabled = c.settings.sound_enabled;
                sound::configure(pack as i64, enabled);
                let _ = store::save_settings(&c.settings);
            }
            sound::play(sound::Sfx::Click);
            if let Some(app) = weak.upgrade() {
                app.set_sound_pack(pack);
            }
        }
    });

    app.on_test_sound(|| {
        sound::play(sound::Sfx::Theme);
    });

    app.on_anti_afk_toggled({
        let core = core.clone();
        let weak = app.as_weak();
        move |on| {
            {
                let mut c = core.borrow_mut();
                c.settings.anti_afk = on;
                c.last_nudge = Instant::now();
                let _ = store::save_settings(&c.settings);
                log(&mut c, format!("anti-afk → {}", if on { "on (F15 every 13 min)" } else { "off" }));
            }
            sound::play(sound::Sfx::Click);
            if let Some(app) = weak.upgrade() {
                push_model(&app, &core.borrow());
            }
        }
    });

    app.on_nudge_afk({
        let core = core.clone();
        move || {
            let n = tracking::nudge_anti_afk();
            let mut c = core.borrow_mut();
            log(&mut c, format!("Anti-AFK: F15 sent to {n} Roblox window(s)."));
            sound::play(sound::Sfx::Click);
        }
    });

    app.on_tracking_save({
        let core = core.clone();
        let weak = app.as_weak();
        move || {
            let Some(app) = weak.upgrade() else { return };
            let webhook = app.get_discord_webhook().to_string();
            let minutes: i64 = app.get_tracking_minutes().trim().parse().unwrap_or(5);
            let enabled = app.get_tracking_enabled();
            let mut c = core.borrow_mut();
            c.settings.discord_webhook = webhook;
            c.settings.tracking_minutes = minutes.clamp(1, 1440);
            c.settings.tracking_enabled = enabled;
            let minutes = c.settings.tracking_minutes;
            let _ = store::save_settings(&c.settings);
            c.last_track = Instant::now();
            log(&mut c, format!("tracking saved ({}, {} min)", if enabled { "on" } else { "off" }, minutes));
            drop(c);
            if let Some(app) = weak.upgrade() {
                app.set_tracking_minutes(minutes.to_string().into());
            }
            sound::play(sound::Sfx::Click);
        }
    });

    app.on_tracking_test({
        let core = core.clone();
        let weak = app.as_weak();
        move || {
            let Some(app) = weak.upgrade() else { return };
            let webhook = app.get_discord_webhook().to_string();
            if webhook.trim().is_empty() {
                app.set_tracking_status("paste a discord webhook url first".into());
                return;
            }
            app.set_tracking_status("sending test…".into());
            let core2 = core.clone();
            let weak2 = weak.clone();
            std::thread::spawn(move || {
                let windows = tracking::roblox_windows();
                let result = if let Some((_pid, hwnd)) = windows.first() {
                    tracking::capture_and_post(&webhook, "roblox", *hwnd, "Test snapshot from RoMulti")
                } else {
                    let _ = tracking::post_discord(&webhook, None, "Test message from RoMulti (no running clients to capture)", None);
                    Ok(())
                };
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(app) = weak2.upgrade() else { return };
                    let mut c = core2.borrow_mut();
                    match result {
                        Ok(()) => {
                            app.set_tracking_status("sent — check your Discord channel".into());
                            log(&mut c, "tracking: test sent ok");
                        }
                        Err(e) => {
                            app.set_tracking_status(format!("error: {e}").into());
                            log(&mut c, format!("tracking test: {e}"));
                        }
                    }
                });
            });
        }
    });

    app.on_tracking_capture_now({
        let core = core.clone();
        let weak = app.as_weak();
        let busy = tracking_busy.clone();
        move || {
            run_tracking_capture(core.clone(), weak.clone(), busy.clone());
        }
    });

    app.on_bypass_profile_cycle({
        let core = core.clone();
        let weak = app.as_weak();
        move || {
            let mut c = core.borrow_mut();
            let next = (c.settings.bypass_profile + 1) % bypass::PROFILES.len() as i64;
            c.settings.bypass_profile = next;
            let _ = store::save_settings(&c.settings);
            let name = bypass::profile(next).name;
            log(&mut c, format!("bypass profile → {name}"));
            if let Some(app) = weak.upgrade() {
                app.set_bypass_profile_name(name.into());
            }
            sound::play(sound::Sfx::Click);
        }
    });

    app.on_bypass_start({
        let core = core.clone();
        let weak = app.as_weak();
        move || {
            let core2 = core.clone();
            let weak2 = weak.clone();
            // Read the profile on the event-loop thread; the worker only
            // touches the filesystem and processes.
            let profile_id = core2.borrow().settings.bypass_profile;
            let profile_name = bypass::profile(profile_id).name;
            std::thread::spawn(move || {
                let r = bypass::start(profile_id);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(app) = weak2.upgrade() else { return };
                    let mut c = core2.borrow_mut();
                    match r {
                        Ok(()) => log(&mut c, format!("BYPASS: started [{profile_name}]")),
                        Err(e) => log(&mut c, format!("warn: bypass: {e}")),
                    }
                    drop(c);
                    refresh(&app, &core2);
                });
            });
        }
    });

    app.on_bypass_stop({
        let core = core.clone();
        move || {
            bypass::stop();
            let mut c = core.borrow_mut();
            log(&mut c, "BYPASS: stop issued".to_string());
            sound::play(sound::Sfx::Click);
        }
    });

    app.on_bypass_download({
        let core = core.clone();
        let weak = app.as_weak();
        move || {
            let core2 = core.clone();
            let weak2 = weak.clone();
            {
                let mut c = core2.borrow_mut();
                log(&mut c, "bypass: downloading the latest GoodbyeDPI release…");
            }
            std::thread::spawn(move || {
                let r = bypass::download();
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(app) = weak2.upgrade() else { return };
                    let mut c = core2.borrow_mut();
                    match r {
                        Ok(()) => log(&mut c, "bypass: installed ok".to_string()),
                        Err(e) => log(&mut c, format!("warn: bypass download: {e}")),
                    }
                    drop(c);
                    refresh(&app, &core2);
                });
            });
        }
    });

    app.on_bypass_test({
        let core = core.clone();
        let weak = app.as_weak();
        move || {
            let core2 = core.clone();
            let weak2 = weak.clone();
            std::thread::spawn(move || {
                let r = bypass::test_cdn();
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(app) = weak2.upgrade() else { return };
                    let mut c = core2.borrow_mut();
                    log(&mut c, format!("bypass test: {r}"));
                    drop(c);
                    refresh(&app, &core2);
                });
            });
        }
    });

    app.on_apply_custom({
        let core = core.clone();
        let weak = app.as_weak();
        move |path| {
            let path = path.to_string();
            let mut c = core.borrow_mut();
            c.settings.custom_client_dir = path.clone();
            let _ = store::save_settings(&c.settings);
            if path.trim().is_empty() || launcher::resolve_client_in_path(&path).is_some() {
                let label = launcher::client_label(&c.settings.custom_client_dir);
                log(&mut c, format!("client → {label}"));
            } else {
                log(&mut c, "warn: no RobloxPlayerBeta.exe under that path — auto-detect will be used".to_string());
            }
            drop(c);
            if let Some(app) = weak.upgrade() {
                refresh(&app, &core);
            }
        }
    });

    app.on_refresh_client({
        let core = core.clone();
        move || {
            let label = launcher::client_label(&core.borrow().settings.custom_client_dir);
            let mut c = core.borrow_mut();
            log(&mut c, format!("client: {label}"));
        }
    });

    app.on_open_data(move || {
        let dir = store::data_dir();
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::process::Command::new("explorer.exe").arg(&dir).spawn();
    });

    app.on_clear_logs({
        let core = core.clone();
        let weak = app.as_weak();
        move || {
            {
                let mut c = core.borrow_mut();
                c.logs.clear();
            }
            if let Some(app) = weak.upgrade() {
                push_model(&app, &core.borrow());
            }
        }
    });

    let timer = slint::Timer::default();
    let tick = Rc::new(RefCell::new(0u32));
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(2), {
        let core = core.clone();
        let weak = app.as_weak();
        let tracking_busy = tracking_busy.clone();
        let tick = tick.clone();
        move || {
            let mut changed = false;
            {
                let mut t = tick.borrow_mut();
                *t += 1;
                if *t % 15 == 0 {
                    changed = true;
                }
            }
            let mut playtime_dirty = false;
            {
                let mut c = core.borrow_mut();
                let now = Instant::now();
                let dead: Vec<i64> = c
                    .running
                    .iter()
                    .filter(|(_, pid)| !launcher::process_alive(**pid))
                    .map(|(uid, _)| *uid)
                    .collect();
                for uid in dead {
                    let name = c
                        .accounts
                        .iter()
                        .find(|a| a.user_id == uid)
                        .map(account_title)
                        .unwrap_or_else(|| uid.to_string());
                    c.running.remove(&uid);
                    end_session(&mut c, uid);
                    log(&mut c, format!("stopped {name}: client closed"));
                    changed = true;
                    playtime_dirty = true;
                }
                let stale: Vec<i64> = c
                    .launching
                    .iter()
                    .filter(|(_, t)| now.duration_since(**t) > Duration::from_secs(90))
                    .map(|(uid, _)| *uid)
                    .collect();
                for uid in stale {
                    c.launching.remove(&uid);
                    log(&mut c, "warn: launch timed out (90s), state reset".to_string());
                    changed = true;
                }
                if c.settings.anti_afk && now.duration_since(c.last_nudge) > Duration::from_secs(13 * 60) {
                    c.last_nudge = now;
                    let n = tracking::nudge_anti_afk();
                    if n > 0 {
                        log(&mut c, format!("Anti-AFK: F15 sent to {n} Roblox window(s)."));
                        changed = true;
                    }
                }
                if !c.sessions.is_empty() && now.duration_since(c.last_play_save) > Duration::from_secs(45) {
                    c.last_play_save = now;
                    let _ = store::save_accounts(&c.accounts);
                    playtime_dirty = true;
                }
                if playtime_dirty {
                    changed = true;
                }
            }
            if let Some(app) = weak.upgrade() {
                app.set_bypass_status(bypass_status_text().into());
                // Keep the maximize/restore glyph honest even if the window was
                // maximized by a native shortcut (Win+Up, drag to the top…).
                app.set_win_maximized(app.window().is_maximized());
                if changed {
                    refresh(&app, &core);
                }
            }
            run_tracking_tick(core.clone(), weak.clone(), tracking_busy.clone());
        }
    });

    app.show()?;
    apply_window_chrome(&app.window());
    let result = app.run();
    {
        let mut c = core.borrow_mut();
        let uids: Vec<i64> = c.sessions.keys().copied().collect();
        for uid in uids {
            end_session(&mut c, uid);
        }
    }
    let _ = timer;
    let _ = tracking_busy;
    result
}

fn bypass_status_text() -> String {
    if bypass::is_running() {
        "status: RUNNING (WinDivert active)".into()
    } else if bypass::find_exe().is_some() {
        "status: installed, not running".into()
    } else {
        "status: not downloaded".into()
    }
}

// Native HWND of the (single) slint window, used for the custom title-bar drag.
fn window_hwnd(window: &slint::Window) -> Option<*mut core::ffi::c_void> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = window.window_handle();
    let raw = handle.window_handle().ok()?.as_raw();
    match raw {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get() as *mut core::ffi::c_void),
        _ => None,
    }
}

// The frameless window is a plain popup on Windows, so ask DWM for the rounded
// corners that decorated windows get automatically.
fn apply_window_chrome(window: &slint::Window) {
    let Some(hwnd) = window_hwnd(window) else { return };
    unsafe {
        use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
        // DWMWA_WINDOW_CORNER_PREFERENCE = 33, DWMWCP_ROUND = 2.
        let pref: i32 = 2;
        let _ = DwmSetWindowAttribute(
            hwnd,
            33,
            &pref as *const i32 as *const core::ffi::c_void,
            4,
        );
    }
}

fn run_tracking_tick(core: CoreRc, weak: slint::Weak<AppWindow>, busy: Arc<AtomicBool>) {
    let (enabled, webhook, due) = {
        let c = core.borrow();
        let s = &c.settings;
        let due = c.last_track.elapsed() >= Duration::from_secs((s.tracking_minutes.max(1) * 60) as u64);
        (s.tracking_enabled, s.discord_webhook.clone(), due)
    };
    if !enabled || webhook.trim().is_empty() || !due {
        return;
    }
    run_tracking_capture(core, weak, busy);
}

fn run_tracking_capture(core: CoreRc, weak: slint::Weak<AppWindow>, busy: Arc<AtomicBool>) {
    if busy.swap(true, Ordering::SeqCst) {
        return;
    }
    {
        let mut c = core.borrow_mut();
        c.last_track = Instant::now();
    }
    let (webhook, targets) = {
        let c = core.borrow();
        let t: Vec<(i64, String, u32)> = c
            .accounts
            .iter()
            .filter_map(|a| {
                c.running
                    .get(&a.user_id)
                    .map(|pid| (a.user_id, a.user_name.clone(), *pid))
            })
            .collect();
        (c.settings.discord_webhook.clone(), t)
    };
    if webhook.trim().is_empty() {
        busy.store(false, Ordering::SeqCst);
        return;
    }
    let core2 = core.clone();
    let weak2 = weak.clone();
    std::thread::spawn(move || {
        let mut sent = 0usize;
        let mut total = 0usize;
        if !targets.is_empty() {
            let windows = tracking::roblox_windows();
            for (_uid, uname, pid) in &targets {
                total += 1;
                let Some((_, hwnd)) = windows.iter().find(|(p, _)| p == pid) else { continue };
                if tracking::capture_and_post(&webhook, uname, *hwnd, "auto").is_ok() {
                    sent += 1;
                }
                std::thread::sleep(Duration::from_millis(400));
            }
        }
        busy.store(false, Ordering::SeqCst);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(app) = weak2.upgrade() else { return };
            let mut c = core2.borrow_mut();
            if total == 0 {
                log(&mut c, "tracking: no running clients — skipped");
            } else {
                log(&mut c, format!("tracking: sent {sent} of {total} snapshot(s)"));
                app.set_tracking_status(format!("last: {sent}/{total} sent").into());
            }
            drop(c);
            refresh(&app, &core2);
        });
    });
}
