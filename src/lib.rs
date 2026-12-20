//! 6Weight: weight stages and an in-game menu for PengVIn (native mod ABI v1).
//!
//! The body is driven by the game's own Weight attribute (14, ranks 0-100), the same one
//! Villain Wear's "Weight (Game)" slider and Kerosene's Health & Fitness page use. Writes go to
//! the playing character (Jason or Lucia) and to the live player ped, which reads its character's
//! ranks only when it is built.

mod logic;

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use pengvin_mod::actions::{ActionId, KeyChord, PadChord};
use pengvin_mod::config::ConfigId;
use pengvin_mod::input::{
    MOD_SHIFT, PAD_A, PAD_ALL_BUTTONS, PAD_B, PAD_DPAD_DOWN, PAD_DPAD_LEFT, PAD_DPAD_RIGHT, PAD_DPAD_UP,
    PAD_LEFT_SHOULDER, PAD_RIGHT_SHOULDER, PAD_X, Pad, VK_BACK, VK_DOWN, VK_ESCAPE, VK_F8, VK_LEFT, VK_RETURN,
    VK_RIGHT, VK_UP,
};
use pengvin_mod::overlay::Overlay;
use pengvin_mod::{Host, LogLevel, NativeMod, declare_mod};

use logic::{Effect, Input, MODE_NAMES, Menu, Mode, STYLE_NAMES, Settings, Stages, Style};

// Natives for title build 1.0.2.1 (the same hashes Villain Wear and Kerosene use).
const N_PLAYER_PED_ID: u64 = 0x6471_F11F_F69D_8A77;
const N_GET_PLAYER_INDEX: u64 = 0x26A8_372B_B81C_7A4F;
const N_PLAYER_CHARACTER_HASH: u64 = 0x6BB6_83FC_651C_CE47;
const N_CHAR_ID: u64 = 0x0CDE_8ACB_5D22_736D;
const N_CHAR_ATTR_GET: u64 = 0x5BEA_2E0B_9957_1F5A;
const N_CHAR_ATTR_SET: u64 = 0xC944_1974_E6FA_0BD7;
const N_PED_ATTR_GET: u64 = 0xD6FB_F21F_5B37_1DC1;
const N_PED_ATTR_SET: u64 = 0xA2B8_2B1A_A25E_D1FD;
const N_IS_CUTSCENE_PLAYING: u64 = 0x5729_0336_25ED_A6F2;

const ATTR_WEIGHT: u64 = 14;
const CHAR_LUCIA: u32 = 0xD058_819F;
const CHAR_JASON: u32 = 0x072B_3FF4;
/// Key used for anyone who is not Jason or Lucia (model swaps): ped only, nothing on a character.
const OTHER: u32 = 0;

/// Frames between checks of who is playing and whether the game put its own weight back.
const CHECK_FRAMES: u32 = 30;
const SAVE_EVERY: Duration = Duration::from_secs(5);
const PAD_REPEAT_FIRST: Duration = Duration::from_millis(380);
const PAD_REPEAT_NEXT: Duration = Duration::from_millis(110);
/// Default menu hotkeys; both can be rebound in Pause > Settings > PengVIn > Mods.
const DEFAULT_KEY: KeyChord = KeyChord::key(VK_F8);
const DEFAULT_PAD: PadChord = PadChord::new(PAD_DPAD_DOWN | PAD_X);

type Ped = [u64; 2];

#[derive(Default)]
struct PadState {
    held: u32,
    repeat_at: Option<Instant>,
}

struct State {
    settings: Settings,
    custom: Option<Stages>,
    stages: Stages,
    menu: Menu,
    /// Weight level (0-100, fractional) of the character being played.
    level: f64,
    /// Character the level belongs to; `None` until one has been read.
    character: Option<u32>,
    /// Per character: saved level and the game's own rank when 6Weight first saw them.
    saved: HashMap<u32, (f64, i32)>,
    last_applied: i32,
    last_stage: usize,
    level_dirty: bool,
    config_dirty: bool,
    reset: bool,
    save_dirty: bool,
    last_save: Instant,
    pad: PadState,
    in_cutscene: bool,
    /// The menu hotkey as the player has bound it, for the menu's hint line.
    menu_binding: String,
    /// Controller buttons of the menu hotkey, kept out of menu navigation.
    menu_pad: u32,
}

impl State {
    fn rebuild_stages(&mut self) {
        self.stages = self.custom.clone().unwrap_or_else(|| Stages::even(self.settings.stage_count));
        self.last_stage = self.stages.index_of(self.level);
    }

    fn apply_effect(&mut self, fx: Effect) {
        if fx.level_changed {
            self.level_dirty = true;
        }
        if fx.settings_changed {
            self.config_dirty = true;
            if self.custom.is_none() && self.stages.len() != self.settings.stage_count {
                self.rebuild_stages();
            }
        }
        if fx.reset {
            self.reset = true;
        }
    }
}

struct SixWeight {
    host: Host,
    state: Mutex<State>,
    saved_path: PathBuf,
    cfg: [AtomicU32; 7],
    /// Hotkey ids: open menu, gain a stage, lose a stage.
    act: [AtomicU32; 3],
}

// Indices into `cfg`.
const C_STAGES: usize = 0;
const C_MODE: usize = 1;
const C_STYLE: usize = 2;
const C_MINUTES: usize = 3;
const C_PAUSED: usize = 4;
const C_HUD: usize = 5;
const C_TOASTS: usize = 6;

const A_MENU: usize = 0;

impl SixWeight {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn id(&self, i: usize) -> ConfigId {
        self.cfg[i].load(Ordering::Acquire)
    }

    fn call<const N: usize>(&self, hash: u64, args: &[u64]) -> Option<[u64; N]> {
        let n = self.host.natives();
        if !n.on_script_thread() || !n.exists(hash) {
            return None;
        }
        // SAFETY: only reached on the title's script thread, with the argument cells each native takes.
        unsafe { n.call::<N>(hash, args) }
    }

    fn player(&self) -> Option<Ped> {
        self.call::<2>(N_PLAYER_PED_ID, &[]).filter(|p| p[0] | p[1] != 0)
    }

    /// The hash of the story character being played, or `OTHER`.
    fn character(&self) -> u32 {
        let Some(idx) = self.call::<1>(N_GET_PLAYER_INDEX, &[]) else { return OTHER };
        let Some(h) = self.call::<1>(N_PLAYER_CHARACTER_HASH, &[idx[0] as u32 as u64]) else { return OTHER };
        match h[0] as u32 {
            c @ (CHAR_LUCIA | CHAR_JASON) => c,
            _ => OTHER,
        }
    }

    fn char_id(&self, character: u32) -> Option<u64> {
        if character == OTHER {
            return None;
        }
        let id = self.call::<1>(N_CHAR_ID, &[u64::from(character)])?[0] as i32;
        (id >= 0).then_some(id as u32 as u64)
    }

    fn sane(v: u64) -> Option<i32> {
        let v = v as i32;
        (0..=1000).contains(&v).then_some(v)
    }

    fn game_weight(&self, character: u32, ped: Ped) -> Option<i32> {
        if let Some(cid) = self.char_id(character)
            && let Some(v) = self.call::<1>(N_CHAR_ATTR_GET, &[cid, ATTR_WEIGHT]).and_then(|r| Self::sane(r[0]))
        {
            return Some(v.min(100));
        }
        self.ped_weight(ped)
    }

    fn ped_weight(&self, ped: Ped) -> Option<i32> {
        self.call::<1>(N_PED_ATTR_GET, &[ped[0], ped[1], ATTR_WEIGHT]).and_then(|r| Self::sane(r[0]))
    }

    fn set_weight(&self, character: u32, ped: Ped, rank: i32) {
        let rank = rank.clamp(0, 100) as u64;
        if let Some(cid) = self.char_id(character) {
            let _ = self.call::<1>(N_CHAR_ATTR_SET, &[cid, ATTR_WEIGHT, rank]);
        }
        let _ = self.call::<1>(N_PED_ATTR_SET, &[ped[0], ped[1], ATTR_WEIGHT, rank]);
    }

    fn cutscene(&self) -> bool {
        self.call::<1>(N_IS_CUTSCENE_PLAYING, &[]).is_some_and(|r| r[0] & 0xFF != 0)
    }

    fn write_saved(&self, st: &State) {
        let mut rows: Vec<(u32, f64, i32)> = st.saved.iter().map(|(k, (l, o))| (*k, *l, *o)).collect();
        rows.sort_by_key(|r| r.0);
        if let Err(e) = std::fs::write(&self.saved_path, logic::format_saved(&rows)) {
            self.host.log(LogLevel::Warn, &format!("6weight: could not save weights: {e}"));
        }
    }

    /// Pushes settings changed in the overlay menu to the host's typed settings (Mods tab).
    fn push_config(&self, s: &Settings) {
        let c = self.host.config();
        let _ = c.set_int(self.id(C_STAGES), s.stage_count as i64);
        let _ = c.set_choice(self.id(C_MODE), s.mode as u32);
        let _ = c.set_choice(self.id(C_STYLE), s.style as u32);
        let _ = c.set_float(self.id(C_MINUTES), s.minutes_per_stage);
        let _ = c.set_bool(self.id(C_PAUSED), s.paused);
        let _ = c.set_bool(self.id(C_HUD), s.hud);
        let _ = c.set_bool(self.id(C_TOASTS), s.toasts);
    }

    fn menu_input(&self, input: Input) {
        let mut st = self.lock();
        let st = &mut *st;
        let fx = st.menu.input(input, &mut st.settings, &st.stages, &mut st.level);
        st.apply_effect(fx);
    }

    /// Gain (`dir > 0`) or lose one stage from a hotkey.
    fn step_stage(&self, dir: i32) {
        let mut st = self.lock();
        if st.character.is_none() {
            return;
        }
        st.level = logic::step_stage(st.level, &st.stages, dir);
        st.level_dirty = true;
    }

    fn toggle_menu(&self) {
        let mut st = self.lock();
        st.menu.open = !st.menu.open;
        let open = st.menu.open;
        drop(st);
        let _ = self.host.input().focus(open);
    }
}

impl NativeMod for SixWeight {
    const HAS_OVERLAY: bool = true;
    const HAS_KEY_LISTENER: bool = true;
    const HAS_GAMEPAD_LISTENER: bool = true;

    fn init(host: Host) -> Result<Self, String> {
        let data = PathBuf::from(host.data_dir());
        let _ = std::fs::create_dir_all(&data);
        let saved_path = data.join("weights.txt");
        let saved = std::fs::read_to_string(&saved_path)
            .map(|t| logic::parse_saved(&t).into_iter().map(|(k, l, o)| (k, (l, o))).collect())
            .unwrap_or_default();
        // Custom stages: `stages.txt` in the mod's folder or its data folder.
        let custom = [PathBuf::from(host.mod_dir()).join("stages.txt"), data.join("stages.txt")]
            .iter()
            .find_map(|p| std::fs::read_to_string(p).ok().and_then(|t| Stages::parse(&t)));
        let settings = Settings::default();
        let stages = custom.clone().unwrap_or_else(|| Stages::even(settings.stage_count));
        host.log(
            LogLevel::Info,
            &format!(
                "6weight loaded: {} stages{}, data in {}",
                stages.len(),
                if custom.is_some() { " from stages.txt" } else { "" },
                data.display()
            ),
        );
        Ok(Self {
            host,
            saved_path,
            cfg: Default::default(),
            act: Default::default(),
            state: Mutex::new(State {
                settings,
                custom,
                stages,
                menu: Menu::default(),
                level: 50.0,
                character: None,
                saved,
                last_applied: -1,
                last_stage: 0,
                level_dirty: false,
                config_dirty: false,
                reset: false,
                save_dirty: false,
                last_save: Instant::now(),
                pad: PadState::default(),
                in_cutscene: false,
                menu_binding: "F8".to_owned(),
                menu_pad: DEFAULT_PAD.buttons,
            }),
        })
    }

    fn register(&self, host: Host) -> Result<(), String> {
        let user = std::ptr::from_ref(self) as usize;
        let c = host.config();
        let d = Settings::default();
        let fail = |k: &str| format!("6weight: could not register setting '{k}'");
        let ids = [
            c.register_int(
                "stage_count",
                "Number of stages",
                "How many weight stages the 0-100 Weight range is split into (ignored when stages.txt is used).",
                d.stage_count as i64,
                logic::MIN_STAGES as i64,
                logic::MAX_STAGES as i64,
                1,
                Some(on_int),
                user,
            )
            .ok_or_else(|| fail("stage_count"))?,
            c.register_choice(
                "mode",
                "Progression",
                "Manual keeps the weight you pick; Gain or Lose moves it while you play.",
                MODE_NAMES,
                d.mode as u32,
                Some(on_choice),
                user,
            )
            .ok_or_else(|| fail("mode"))?,
            c.register_choice(
                "style",
                "Body changes",
                "Smooth changes the body a point at a time; Stage jumps changes it only at each new stage.",
                STYLE_NAMES,
                d.style as u32,
                Some(on_choice),
                user,
            )
            .ok_or_else(|| fail("style"))?,
            c.register_float(
                "minutes_per_stage",
                "Minutes per stage",
                "Minutes of play to move one stage while gaining or losing.",
                d.minutes_per_stage,
                logic::MIN_MINUTES,
                logic::MAX_MINUTES,
                0.5,
                Some(on_float),
                user,
            )
            .ok_or_else(|| fail("minutes_per_stage"))?,
            c.register_bool("paused", "Pause progression", "Holds the current weight.", d.paused, Some(on_bool), user)
                .ok_or_else(|| fail("paused"))?,
            c.register_bool("hud", "HUD badge", "Shows the current stage in a corner.", d.hud, Some(on_bool), user)
                .ok_or_else(|| fail("hud"))?,
            c.register_bool(
                "toasts",
                "Stage messages",
                "Shows a message when a new stage is reached.",
                d.toasts,
                Some(on_bool),
                user,
            )
            .ok_or_else(|| fail("toasts"))?,
        ];
        for (slot, id) in self.cfg.iter().zip(ids) {
            slot.store(id, Ordering::Release);
        }
        c.register_button(
            "open_menu",
            "Open 6Weight menu",
            "Opens the in-game weight menu.",
            on_open_button,
            user,
        );
        // Hotkeys: shown and rebindable (any key or controller chord) under Pause > Settings > PengVIn > Mods.
        let a = host.actions();
        let acts = [
            a.action("menu", "Open / close 6Weight menu")
                .description("Opens or closes the 6Weight menu.")
                .default_key(DEFAULT_KEY)
                .default_pad(DEFAULT_PAD)
                .on_trigger(on_menu_hotkey, user),
            a.action("gain_stage", "Gain a stage")
                .description("Moves straight to the next heavier stage.")
                .on_trigger(on_gain_hotkey, user),
            a.action("lose_stage", "Lose a stage")
                .description("Moves straight to the next lighter stage.")
                .on_trigger(on_lose_hotkey, user),
        ];
        for (slot, id) in self.act.iter().zip(acts) {
            slot.store(id.ok_or("6weight: could not register a hotkey")?, Ordering::Release);
        }
        // Load what the host persisted.
        let mut st = self.lock();
        st.settings = Settings {
            stage_count: (c.get_int(ids[C_STAGES]).clamp(logic::MIN_STAGES as i64, logic::MAX_STAGES as i64)) as usize,
            mode: Mode::from_index(c.get_choice(ids[C_MODE])),
            style: Style::from_index(c.get_choice(ids[C_STYLE])),
            minutes_per_stage: c.get_float(ids[C_MINUTES]).clamp(logic::MIN_MINUTES, logic::MAX_MINUTES),
            paused: c.get_bool(ids[C_PAUSED]),
            hud: c.get_bool(ids[C_HUD]),
            toasts: c.get_bool(ids[C_TOASTS]),
        };
        st.rebuild_stages();
        Ok(())
    }

    fn tick(&self, frame: u32, dt: f64, player_ready: bool) {
        let Ok(mut guard) = self.state.try_lock() else { return };
        let st = &mut *guard;

        if st.config_dirty {
            st.config_dirty = false;
            let s = st.settings.clone();
            drop(guard);
            self.push_config(&s);
            return;
        }
        if frame.is_multiple_of(CHECK_FRAMES) {
            let ext = self.host.actions_ext();
            let id = self.act[A_MENU].load(Ordering::Acquire);
            if let Some(text) = ext.format_binding(id).filter(|t| !t.trim().is_empty()) {
                st.menu_binding = text;
            }
            if let Some((_, pad)) = ext.get_binding(id) {
                st.menu_pad = pad.buttons;
            }
        }
        if !player_ready {
            st.character = None;
            return;
        }
        let Some(ped) = self.player() else { return };

        // Who is playing? Load their level when it changes.
        if st.character.is_none() || frame.is_multiple_of(CHECK_FRAMES) {
            let who = self.character();
            if st.character != Some(who) {
                let own = self.game_weight(who, ped).unwrap_or(50);
                let entry = st.saved.entry(who).or_insert((f64::from(own), own));
                st.level = entry.0;
                st.character = Some(who);
                st.last_applied = -1;
                st.last_stage = st.stages.index_of(st.level);
                self.host.log(
                    LogLevel::Info,
                    &format!("6weight: playing {who:#010x}, game weight {own}, level {:.1}", st.level),
                );
            }
            st.in_cutscene = self.cutscene();
        }
        let Some(who) = st.character else { return };

        if st.reset {
            st.reset = false;
            let own = st.saved.get(&who).map_or(50, |e| e.1);
            st.level = f64::from(own.clamp(0, 100));
            st.level_dirty = true;
            if st.settings.toasts {
                self.host.toast("6Weight: back to the game's own weight", 2_500);
            }
        }

        // Progression only counts real play: not in menus, cutscenes or with the 6Weight menu open.
        if !st.in_cutscene && !st.menu.open {
            st.level = logic::advance(st.level, &st.settings, &st.stages, dt);
        }

        let rank = logic::body_rank(st.level, &st.settings, &st.stages);
        let recheck = frame.is_multiple_of(CHECK_FRAMES) && self.ped_weight(ped) != Some(rank);
        if rank != st.last_applied || st.level_dirty || recheck {
            self.set_weight(who, ped, rank);
            st.last_applied = rank;
            st.level_dirty = false;
        }
        if let Some(e) = st.saved.get_mut(&who)
            && (e.0 - st.level).abs() > 1e-6
        {
            e.0 = st.level;
            st.save_dirty = true;
        }

        let stage = st.stages.index_of(st.level);
        if stage != st.last_stage {
            if st.settings.toasts && !st.menu.open {
                let up = stage > st.last_stage;
                self.host.toast(
                    &format!("6Weight: {} {}", if up { "gained to" } else { "slimmed to" }, st.stages.label(stage)),
                    3_000,
                );
            }
            st.last_stage = stage;
        }

        if st.save_dirty && st.last_save.elapsed() >= SAVE_EVERY {
            st.save_dirty = false;
            st.last_save = Instant::now();
            self.write_saved(st);
        }
    }

    fn overlay(&self, surface: &Overlay) {
        let Ok(st) = self.state.try_lock() else { return };
        let u = (surface.height / 1080.0).max(0.6);
        let white = [0.95, 0.95, 0.97, 1.0];
        let dim = [0.70, 0.72, 0.78, 1.0];
        let accent = [0.98, 0.62, 0.36, 1.0];
        let bg = [0.06, 0.07, 0.10, 0.90];
        let stage = st.stages.index_of(st.level);

        if st.menu.open {
            let lines = st.menu.lines(&st.settings, &st.stages, st.level, st.custom.is_some());
            let row_h = 34.0 * u;
            let w = 520.0 * u;
            let head = 96.0 * u;
            let h = head + row_h * lines.len() as f32 + 46.0 * u;
            let x = 60.0 * u;
            let y = ((surface.height - h) * 0.5).max(20.0 * u);
            surface.rect(x, y, w, h, bg, 10.0 * u);
            surface.outline(x, y, w, h, [accent[0], accent[1], accent[2], 0.7], 10.0 * u, 1.5 * u);
            surface.text(x + 20.0 * u, y + 16.0 * u, "6WEIGHT", 1.5 * u, accent, 0);
            surface.text(x + w - 20.0 * u, y + 22.0 * u, &st.stages.label(stage), 1.0 * u, white, 2);
            // Stage bar: one segment per stage, the current one filled by progress.
            let (bx, by, bw, bh) = (x + 20.0 * u, y + 60.0 * u, w - 40.0 * u, 12.0 * u);
            let n = st.stages.len();
            let gap = 4.0 * u;
            let seg = (bw - gap * (n - 1) as f32) / n as f32;
            for i in 0..n {
                let sx = bx + i as f32 * (seg + gap);
                surface.rect(sx, by, seg, bh, [0.22, 0.23, 0.28, 1.0], 3.0 * u);
                let fill = if i < stage {
                    1.0
                } else if i == stage {
                    if i + 1 == n { 1.0 } else { st.stages.progress(st.level) as f32 }
                } else {
                    0.0
                };
                if fill > 0.0 {
                    surface.rect(sx, by, (seg * fill).max(2.0 * u), bh, accent, 3.0 * u);
                }
            }
            for (i, (label, value)) in lines.iter().enumerate() {
                let ry = y + head + i as f32 * row_h;
                let sel = i == st.menu.cursor;
                if sel {
                    surface.rect(x + 10.0 * u, ry, w - 20.0 * u, row_h - 4.0 * u, [0.98, 0.62, 0.36, 0.20], 6.0 * u);
                }
                let ty = ry + 7.0 * u;
                surface.text(x + 22.0 * u, ty, label, 0.95 * u, if sel { white } else { dim }, 0);
                let v = if sel && !value.is_empty() { format!("\u{2039} {value} \u{203a}") } else { value.clone() };
                surface.text(x + w - 22.0 * u, ty, &v, 0.95 * u, white, 2);
            }
            let hint = format!(
                "Arrows / D-pad  \u{00b7}  Shift or LB/RB = big steps  \u{00b7}  {} or B closes",
                st.menu_binding
            );
            surface.text(x + w * 0.5, y + h - 32.0 * u, &hint, 0.75 * u, dim, 1);
        } else if st.settings.hud && st.character.is_some() {
            let label = format!("{}  \u{00b7}  {:.0}", st.stages.label(stage), st.level);
            let (tw, th) = surface.measure(&label, 0.85 * u);
            let (w, h) = (tw + 28.0 * u, th + 22.0 * u);
            let (x, y) = (surface.width - w - 24.0 * u, 24.0 * u);
            surface.rect(x, y, w, h, [bg[0], bg[1], bg[2], 0.75], 6.0 * u);
            let p = if stage + 1 == st.stages.len() { 1.0 } else { st.stages.progress(st.level) as f32 };
            surface.rect(x, y + h - 3.0 * u, w * p, 3.0 * u, accent, 0.0);
            surface.text(x + 14.0 * u, y + (h - th) * 0.5, &label, 0.85 * u, white, 0);
        }
    }

    fn on_key(&self, vk: u8, down: bool, _repeats: u16, modifiers: u8) -> bool {
        // The menu hotkey itself never gets here: the host fires and consumes it first.
        if !self.lock().menu.open {
            return false;
        }
        let shift = modifiers & MOD_SHIFT != 0;
        let input = match vk {
            VK_UP => Input::Up,
            VK_DOWN => Input::Down,
            VK_LEFT if shift => Input::BigLeft,
            VK_RIGHT if shift => Input::BigRight,
            VK_LEFT => Input::Left,
            VK_RIGHT => Input::Right,
            VK_RETURN => Input::Accept,
            VK_BACK | VK_ESCAPE => Input::Back,
            _ => return false,
        };
        if down {
            self.menu_input(input);
            if !self.lock().menu.open {
                let _ = self.host.input().focus(false);
            }
        }
        true
    }

    fn on_gamepad(&self, _slot: u32, connected: bool, pad: &mut Pad) -> u32 {
        if !connected {
            return 0;
        }
        let now = Instant::now();
        let buttons = pad.buttons;
        let mut st = self.lock();
        let mut pressed = buttons & !st.pad.held;
        st.pad.held = buttons;
        if !st.menu.open {
            return 0;
        }
        // While the menu hotkey's controller chord is held (it opens and closes the menu through the
        // host), its buttons don't also move around the menu.
        let chord = st.menu_pad;
        let in_chord = chord != 0 && chord.count_ones() > 1 && buttons & chord == chord;
        if in_chord {
            pressed &= !chord;
        }

        let dirs = [
            (PAD_DPAD_UP, Input::Up),
            (PAD_DPAD_DOWN, Input::Down),
            (PAD_DPAD_LEFT, Input::Left),
            (PAD_DPAD_RIGHT, Input::Right),
            (PAD_LEFT_SHOULDER, Input::BigLeft),
            (PAD_RIGHT_SHOULDER, Input::BigRight),
        ];
        let mut inputs = Vec::new();
        for (bit, input) in dirs {
            if pressed & bit != 0 {
                inputs.push(input);
                st.pad.repeat_at = Some(now + PAD_REPEAT_FIRST);
            } else if !in_chord && buttons & bit != 0 && st.pad.repeat_at.is_some_and(|t| now >= t) {
                inputs.push(input);
                st.pad.repeat_at = Some(now + PAD_REPEAT_NEXT);
            }
        }
        if pressed & PAD_A != 0 {
            inputs.push(Input::Accept);
        }
        if pressed & PAD_B != 0 {
            inputs.push(Input::Back);
        }
        for input in inputs {
            let s = &mut *st;
            let fx = s.menu.input(input, &mut s.settings, &s.stages, &mut s.level);
            s.apply_effect(fx);
        }
        let still_open = st.menu.open;
        drop(st);
        if !still_open {
            let _ = self.host.input().focus(false);
        }
        PAD_ALL_BUTTONS
    }

    fn shutdown(&self) {
        let st = self.lock();
        self.write_saved(&st);
        self.host.log(LogLevel::Info, "6weight stopped");
    }
}

fn with_mod(user: usize, f: impl FnOnce(&SixWeight)) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if user != 0 {
            // SAFETY: `user` is the live `SixWeight` pointer registered in `NativeMod::register`.
            f(unsafe { &*(user as *const SixWeight) });
        }
    }));
}

/// Applies a value the player changed in Pause > Settings > PengVIn > Mods.
fn from_host(m: &SixWeight, id: ConfigId, set: impl FnOnce(&mut Settings, usize)) {
    let Some(which) = m.cfg.iter().position(|c| c.load(Ordering::Acquire) == id) else { return };
    let mut st = m.lock();
    set(&mut st.settings, which);
    if which == C_STAGES {
        st.rebuild_stages();
    }
}

unsafe extern "C" fn on_int(user: usize, id: ConfigId, value: i64) {
    with_mod(user, |m| {
        from_host(m, id, |s, w| {
            if w == C_STAGES {
                s.stage_count = value.clamp(logic::MIN_STAGES as i64, logic::MAX_STAGES as i64) as usize;
            }
        });
    });
}

unsafe extern "C" fn on_float(user: usize, id: ConfigId, value: f64) {
    with_mod(user, |m| {
        from_host(m, id, |s, w| {
            if w == C_MINUTES && value.is_finite() {
                s.minutes_per_stage = value.clamp(logic::MIN_MINUTES, logic::MAX_MINUTES);
            }
        });
    });
}

unsafe extern "C" fn on_bool(user: usize, id: ConfigId, value: bool) {
    with_mod(user, |m| {
        from_host(m, id, |s, w| match w {
            C_PAUSED => s.paused = value,
            C_HUD => s.hud = value,
            C_TOASTS => s.toasts = value,
            _ => {}
        });
    });
}

unsafe extern "C" fn on_choice(user: usize, id: ConfigId, index: u32) {
    with_mod(user, |m| {
        from_host(m, id, |s, w| match w {
            C_MODE => s.mode = Mode::from_index(index),
            C_STYLE => s.style = Style::from_index(index),
            _ => {}
        });
    });
}

unsafe extern "C" fn on_open_button(user: usize, _id: ConfigId) {
    with_mod(user, |m| {
        if !m.lock().menu.open {
            m.toggle_menu();
        }
    });
}

unsafe extern "C" fn on_menu_hotkey(user: usize, _id: ActionId) {
    with_mod(user, SixWeight::toggle_menu);
}

unsafe extern "C" fn on_gain_hotkey(user: usize, _id: ActionId) {
    with_mod(user, |m| m.step_stage(1));
}

unsafe extern "C" fn on_lose_hotkey(user: usize, _id: ActionId) {
    with_mod(user, |m| m.step_stage(-1));
}

declare_mod!(SixWeight);
