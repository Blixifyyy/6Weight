//! Pure 6Weight logic: stage tables, progression and the in-game menu model.
//! Nothing here touches the host, so it is unit-tested on its own.

/// The game's Weight attribute runs from 0 (thinnest) to 100 (heaviest).
pub const MIN_RANK: f64 = 0.0;
pub const MAX_RANK: f64 = 100.0;
pub const MIN_STAGES: usize = 2;
pub const MAX_STAGES: usize = 40;
pub const DEFAULT_STAGES: usize = 16;

/// Labels spread across however many stages are configured.
const LABELS: [&str; 16] = [
    "Slim", "Lean", "Fit", "Average", "Soft", "Padded", "Chubby", "Plump", "Round", "Heavy", "Stout", "Fat",
    "Very Fat", "Huge", "Massive", "Immense",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    pub name: String,
    pub rank: f64,
}

/// An ordered list of stages, lightest first. Always holds at least two.
#[derive(Clone, Debug, PartialEq)]
pub struct Stages {
    list: Vec<Stage>,
}

impl Stages {
    /// `count` stages spread evenly over the Weight range.
    pub fn even(count: usize) -> Self {
        let n = count.clamp(MIN_STAGES, MAX_STAGES);
        let list = (0..n)
            .map(|i| {
                let t = i as f64 / (n - 1) as f64;
                let label = LABELS[((t * (LABELS.len() - 1) as f64).round()) as usize];
                Stage { name: label.to_owned(), rank: (MIN_RANK + t * (MAX_RANK - MIN_RANK)).round() }
            })
            .collect();
        Self { list }
    }

    /// Parses a `stages.txt`: one `<rank 0-100> <name>` per line, `#` comments.
    /// Returns `None` when fewer than two valid lines are found.
    pub fn parse(text: &str) -> Option<Self> {
        let mut list: Vec<Stage> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .filter_map(|l| {
                let (num, name) = l.split_once(char::is_whitespace).unwrap_or((l, ""));
                let rank: f64 = num.parse().ok()?;
                rank.is_finite().then_some(())?;
                let rank = rank.clamp(MIN_RANK, MAX_RANK);
                let name = name.trim();
                Some(Stage { name: if name.is_empty() { format!("{rank}") } else { name.to_owned() }, rank })
            })
            .take(MAX_STAGES * 5)
            .collect();
        list.sort_by(|a, b| a.rank.total_cmp(&b.rank));
        list.dedup_by(|a, b| a.rank == b.rank);
        (list.len() >= MIN_STAGES).then_some(Self { list })
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn get(&self, i: usize) -> &Stage {
        &self.list[i.min(self.list.len() - 1)]
    }

    /// Index of the stage `level` has reached (the heaviest stage at or below it).
    pub fn index_of(&self, level: f64) -> usize {
        self.list.iter().rposition(|s| s.rank <= level + 1e-9).unwrap_or(0)
    }

    /// 0..1 progress from the current stage towards the next (1 at the last stage).
    pub fn progress(&self, level: f64) -> f64 {
        let i = self.index_of(level);
        if i + 1 >= self.list.len() {
            return 1.0;
        }
        let (a, b) = (self.list[i].rank, self.list[i + 1].rank);
        ((level - a) / (b - a)).clamp(0.0, 1.0)
    }

    /// Average distance between neighbouring stages, in Weight points.
    pub fn spacing(&self) -> f64 {
        let first = self.list[0].rank;
        let last = self.list[self.list.len() - 1].rank;
        ((last - first) / (self.list.len() - 1) as f64).max(1.0)
    }

    pub fn label(&self, i: usize) -> String {
        format!("Stage {}/{} \u{00b7} {}", i.min(self.len() - 1) + 1, self.len(), self.get(i).name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Manual = 0,
    Gain = 1,
    Lose = 2,
}

pub const MODE_NAMES: &[&str] = &["Manual", "Gain over time", "Lose over time"];

impl Mode {
    pub fn from_index(i: u32) -> Self {
        match i {
            1 => Self::Gain,
            2 => Self::Lose,
            _ => Self::Manual,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// The body changes a point at a time.
    Smooth = 0,
    /// The body jumps when a whole stage is reached.
    Jumps = 1,
}

pub const STYLE_NAMES: &[&str] = &["Smooth", "Stage jumps"];

impl Style {
    pub fn from_index(i: u32) -> Self {
        if i == 1 { Self::Jumps } else { Self::Smooth }
    }
}

/// User-facing settings, mirrored with the host's typed settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub stage_count: usize,
    pub mode: Mode,
    pub style: Style,
    /// Real minutes of play to move one stage while gaining or losing.
    pub minutes_per_stage: f64,
    pub paused: bool,
    pub hud: bool,
    pub toasts: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            stage_count: DEFAULT_STAGES,
            mode: Mode::Manual,
            style: Style::Smooth,
            minutes_per_stage: 10.0,
            paused: false,
            hud: true,
            toasts: true,
        }
    }
}

pub const MIN_MINUTES: f64 = 0.5;
pub const MAX_MINUTES: f64 = 240.0;

/// Moves `level` by the configured rate over `dt` seconds. Returns the new level.
pub fn advance(level: f64, s: &Settings, stages: &Stages, dt: f64) -> f64 {
    if s.paused || s.mode == Mode::Manual || !dt.is_finite() || dt <= 0.0 {
        return level;
    }
    // A long hitch or a load screen must not count as play time.
    let dt = dt.min(0.5);
    let per_sec = stages.spacing() / (s.minutes_per_stage.clamp(MIN_MINUTES, MAX_MINUTES) * 60.0);
    let delta = if s.mode == Mode::Gain { per_sec * dt } else { -per_sec * dt };
    (level + delta).clamp(MIN_RANK, MAX_RANK)
}

/// The Weight rank the body should show for `level`.
pub fn body_rank(level: f64, s: &Settings, stages: &Stages) -> i32 {
    let r = match s.style {
        Style::Smooth => level,
        Style::Jumps => stages.get(stages.index_of(level)).rank,
    };
    r.round().clamp(MIN_RANK, MAX_RANK) as i32
}

/// The level one stage up (`dir > 0`) or down from `level`. Stepping down from part-way
/// through a stage lands on that stage's start first.
pub fn step_stage(level: f64, stages: &Stages, dir: i32) -> f64 {
    let i = stages.index_of(level) as i32;
    let at_start = (stages.get(i as usize).rank - level).abs() < 0.5;
    let target = if dir < 0 && !at_start { i } else { i + dir.signum() };
    stages.get(target.clamp(0, stages.len() as i32 - 1) as usize).rank
}

// ---------------------------------------------------------------- menu

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Stage,
    GainStage,
    LoseStage,
    Weight,
    Mode,
    Speed,
    Style,
    Paused,
    StageCount,
    Hud,
    Toasts,
    Reset,
    Close,
}

pub const ROWS: [Row; 13] = [
    Row::Stage,
    Row::GainStage,
    Row::LoseStage,
    Row::Weight,
    Row::Mode,
    Row::Speed,
    Row::Style,
    Row::Paused,
    Row::StageCount,
    Row::Hud,
    Row::Toasts,
    Row::Reset,
    Row::Close,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Up,
    Down,
    Left,
    Right,
    /// Shift held with left/right: bigger steps.
    BigLeft,
    BigRight,
    Accept,
    Back,
}

/// What a menu input changed, for the glue to act on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Effect {
    pub level_changed: bool,
    pub settings_changed: bool,
    pub reset: bool,
    pub closed: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Menu {
    pub open: bool,
    pub cursor: usize,
}

fn step_choice(cur: u32, n: u32, dir: i32) -> u32 {
    ((cur as i32 + dir).rem_euclid(n as i32)) as u32
}

impl Menu {
    pub fn row(&self) -> Row {
        ROWS[self.cursor.min(ROWS.len() - 1)]
    }

    /// Applies one input to the menu, `settings` and `level`.
    pub fn input(&mut self, input: Input, s: &mut Settings, stages: &Stages, level: &mut f64) -> Effect {
        let mut fx = Effect::default();
        if !self.open {
            return fx;
        }
        let dir = match input {
            Input::Left | Input::BigLeft => -1,
            Input::Right | Input::BigRight => 1,
            Input::Accept => 1,
            _ => 0,
        };
        let big = matches!(input, Input::BigLeft | Input::BigRight);
        match input {
            Input::Up => self.cursor = (self.cursor + ROWS.len() - 1) % ROWS.len(),
            Input::Down => self.cursor = (self.cursor + 1) % ROWS.len(),
            Input::Back => {
                self.open = false;
                fx.closed = true;
            }
            _ => match self.row() {
                Row::Stage => {
                    *level = step_stage(*level, stages, dir);
                    fx.level_changed = true;
                }
                // Select, left or right all do what the row says.
                Row::GainStage | Row::LoseStage => {
                    let dir = if self.row() == Row::GainStage { 1 } else { -1 };
                    *level = step_stage(*level, stages, dir);
                    fx.level_changed = true;
                }
                Row::Weight => {
                    let step = if big { 5.0 } else { 1.0 };
                    *level = (level.round() + step * dir as f64).clamp(MIN_RANK, MAX_RANK);
                    fx.level_changed = true;
                }
                Row::Mode => {
                    s.mode = Mode::from_index(step_choice(s.mode as u32, MODE_NAMES.len() as u32, dir));
                    fx.settings_changed = true;
                }
                Row::Speed => {
                    let m = s.minutes_per_stage;
                    let step = if big { 10.0 } else if m < 2.0 { 0.5 } else if m < 20.0 { 1.0 } else { 5.0 };
                    s.minutes_per_stage = (m + step * dir as f64).clamp(MIN_MINUTES, MAX_MINUTES);
                    fx.settings_changed = true;
                }
                Row::Style => {
                    s.style = Style::from_index(step_choice(s.style as u32, 2, dir));
                    fx.settings_changed = true;
                }
                Row::Paused => {
                    s.paused = !s.paused;
                    fx.settings_changed = true;
                }
                Row::StageCount => {
                    let step = if big { 5 } else { 1 };
                    let n = s.stage_count as i32 + step * dir;
                    s.stage_count = n.clamp(MIN_STAGES as i32, MAX_STAGES as i32) as usize;
                    fx.settings_changed = true;
                }
                Row::Hud => {
                    s.hud = !s.hud;
                    fx.settings_changed = true;
                }
                Row::Toasts => {
                    s.toasts = !s.toasts;
                    fx.settings_changed = true;
                }
                Row::Reset => {
                    if input == Input::Accept {
                        fx.reset = true;
                    }
                }
                Row::Close => {
                    if input == Input::Accept {
                        self.open = false;
                        fx.closed = true;
                    }
                }
            },
        }
        fx
    }

    /// `(label, value)` for every row, for drawing.
    pub fn lines(&self, s: &Settings, stages: &Stages, level: f64, custom_stages: bool) -> Vec<(&'static str, String)> {
        let on = |b: bool| if b { "On".to_owned() } else { "Off".to_owned() };
        ROWS.iter()
            .map(|r| match r {
                Row::Stage => ("Stage", stages.label(stages.index_of(level))),
                Row::GainStage => ("Gain a stage", next_label(stages, level, 1)),
                Row::LoseStage => ("Lose a stage", next_label(stages, level, -1)),
                Row::Weight => ("Weight", format!("{:.0} / 100", level)),
                Row::Mode => ("Progression", MODE_NAMES[s.mode as usize].to_owned()),
                Row::Speed => ("Speed", format!("{} min per stage", trim_num(s.minutes_per_stage))),
                Row::Style => ("Body changes", STYLE_NAMES[s.style as usize].to_owned()),
                Row::Paused => ("Paused", on(s.paused)),
                Row::StageCount => (
                    "Number of stages",
                    if custom_stages { format!("{} (stages.txt)", stages.len()) } else { s.stage_count.to_string() },
                ),
                Row::Hud => ("HUD badge", on(s.hud)),
                Row::Toasts => ("Stage messages", on(s.toasts)),
                Row::Reset => ("Reset", "Back to the game's own weight".to_owned()),
                Row::Close => ("Close", String::new()),
            })
            .collect()
    }
}

/// What a stage step would reach, or a note at either end.
fn next_label(stages: &Stages, level: f64, dir: i32) -> String {
    let to = step_stage(level, stages, dir);
    if (to - level).abs() < 1e-9 {
        return if dir > 0 { "Already heaviest".to_owned() } else { "Already lightest".to_owned() };
    }
    format!("\u{2192} {}", stages.get(stages.index_of(to)).name)
}

pub fn trim_num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 { format!("{v:.0}") } else { format!("{v:.1}") }
}

// ---------------------------------------------------------------- saved weights

/// Per-character saved levels: `<character hash hex> <level> <game's own rank>` per line.
pub fn parse_saved(text: &str) -> Vec<(u32, f64, i32)> {
    text.lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let key = u32::from_str_radix(it.next()?.trim_start_matches("0x"), 16).ok()?;
            let level: f64 = it.next()?.parse().ok()?;
            let own: i32 = it.next().and_then(|v| v.parse().ok()).unwrap_or(-1);
            level.is_finite().then_some((key, level.clamp(MIN_RANK, MAX_RANK), own))
        })
        .collect()
}

pub fn format_saved(rows: &[(u32, f64, i32)]) -> String {
    let mut out = String::from("# 6Weight: character level own_rank\n");
    for (k, l, o) in rows {
        out.push_str(&format!("{k:08x} {l:.3} {o}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn even_stages_span_range() {
        for n in MIN_STAGES..=MAX_STAGES {
            let s = Stages::even(n);
            assert_eq!(s.len(), n);
            assert_eq!(s.get(0).rank, 0.0);
            assert_eq!(s.get(n - 1).rank, 100.0);
        }
        let d = Stages::even(DEFAULT_STAGES);
        assert_eq!(d.len(), 16);
        let names: std::collections::HashSet<_> = (0..16).map(|i| d.get(i).name.clone()).collect();
        assert_eq!(names.len(), 16, "default stages have distinct names");
        let six = Stages::even(6);
        let ranks: Vec<f64> = (0..6).map(|i| six.get(i).rank).collect();
        assert_eq!(ranks, [0.0, 20.0, 40.0, 60.0, 80.0, 100.0]);
        assert_eq!(six.get(0).name, "Slim");
        assert_eq!(six.get(5).name, "Immense");
        assert_eq!(Stages::even(1).len(), 2);
        assert_eq!(Stages::even(99).len(), MAX_STAGES);
    }

    #[test]
    fn gain_and_lose_stage_rows() {
        let stages = Stages::even(6);
        let mut s = Settings::default();
        let mut m = Menu { open: true, cursor: 1 };
        assert_eq!(m.row(), Row::GainStage);
        let mut level = 30.0;
        assert!(m.input(Input::Accept, &mut s, &stages, &mut level).level_changed);
        assert_eq!(level, 40.0);
        m.input(Input::Left, &mut s, &stages, &mut level);
        assert_eq!(level, 60.0, "every input on Gain a stage gains");
        m.cursor = 2;
        assert_eq!(m.row(), Row::LoseStage);
        level = 45.0;
        m.input(Input::Accept, &mut s, &stages, &mut level);
        assert_eq!(level, 40.0);
        m.input(Input::Accept, &mut s, &stages, &mut level);
        assert_eq!(level, 20.0);
        let lines = m.lines(&s, &stages, 100.0, false);
        assert_eq!(lines[1].1, "Already heaviest");
        let lines = m.lines(&s, &stages, 0.0, false);
        assert_eq!(lines[2].1, "Already lightest");
        assert_eq!(step_stage(0.0, &stages, 1), 20.0);
    }

    #[test]
    fn index_and_progress() {
        let s = Stages::even(6);
        assert_eq!(s.index_of(0.0), 0);
        assert_eq!(s.index_of(19.9), 0);
        assert_eq!(s.index_of(20.0), 1);
        assert_eq!(s.index_of(100.0), 5);
        assert!((s.progress(30.0) - 0.5).abs() < 1e-9);
        assert_eq!(s.progress(100.0), 1.0);
    }

    #[test]
    fn parse_custom_stages() {
        let s = Stages::parse("# mine\n0 Twig\n100 Max\n35   Cozy\nbad line\n35 Dup\n").unwrap();
        assert_eq!(s.len(), 3);
        assert_eq!(s.get(1).name, "Cozy");
        assert_eq!(s.get(2).rank, 100.0);
        assert!(Stages::parse("50 Only").is_none());
        assert_eq!(Stages::parse("-5 a\n500 b").unwrap().get(1).rank, 100.0);
    }

    #[test]
    fn gain_takes_configured_time() {
        let stages = Stages::even(6);
        let s = Settings { mode: Mode::Gain, minutes_per_stage: 1.0, ..Settings::default() };
        let mut level = 0.0;
        for _ in 0..(60 * 60) {
            level = advance(level, &s, &stages, 1.0 / 60.0);
        }
        assert!((level - 20.0).abs() < 0.01, "{level}");
        let lose = Settings { mode: Mode::Lose, ..s.clone() };
        assert_eq!(advance(0.0, &lose, &stages, 0.1), 0.0);
        let paused = Settings { paused: true, ..s.clone() };
        assert_eq!(advance(10.0, &paused, &stages, 0.1), 10.0);
        // Hitches are capped.
        assert!(advance(0.0, &s, &stages, 1000.0) < 1.0);
    }

    #[test]
    fn body_rank_styles() {
        let stages = Stages::even(6);
        let mut s = Settings::default();
        assert_eq!(body_rank(37.4, &s, &stages), 37);
        s.style = Style::Jumps;
        assert_eq!(body_rank(37.4, &s, &stages), 20);
        assert_eq!(body_rank(100.0, &s, &stages), 100);
    }

    #[test]
    fn menu_stage_steps() {
        let stages = Stages::even(6);
        let mut s = Settings::default();
        let mut m = Menu { open: true, cursor: 0 };
        let mut level = 30.0;
        m.input(Input::Left, &mut s, &stages, &mut level);
        assert_eq!(level, 20.0);
        m.input(Input::Left, &mut s, &stages, &mut level);
        assert_eq!(level, 0.0);
        m.input(Input::Left, &mut s, &stages, &mut level);
        assert_eq!(level, 0.0);
        for _ in 0..10 {
            m.input(Input::Right, &mut s, &stages, &mut level);
        }
        assert_eq!(level, 100.0);
    }

    #[test]
    fn menu_rows_and_close() {
        let stages = Stages::even(6);
        let mut s = Settings::default();
        let mut m = Menu { open: true, cursor: 0 };
        let mut level = 50.0;
        m.input(Input::Up, &mut s, &stages, &mut level);
        assert_eq!(m.row(), Row::Close);
        m.cursor = ROWS.iter().position(|r| *r == Row::Weight).unwrap();
        assert_eq!(m.row(), Row::Weight);
        m.input(Input::BigRight, &mut s, &stages, &mut level);
        assert_eq!(level, 55.0);
        m.cursor = ROWS.iter().position(|r| *r == Row::StageCount).unwrap();
        let fx = m.input(Input::Right, &mut s, &stages, &mut level);
        assert!(fx.settings_changed);
        assert_eq!(s.stage_count, DEFAULT_STAGES + 1);
        m.cursor = ROWS.iter().position(|r| *r == Row::Mode).unwrap();
        m.input(Input::Left, &mut s, &stages, &mut level);
        assert_eq!(s.mode, Mode::Lose);
        let fx = m.input(Input::Back, &mut s, &stages, &mut level);
        assert!(fx.closed && !m.open);
        assert_eq!(m.input(Input::Down, &mut s, &stages, &mut level), Effect::default());
        assert_eq!(m.lines(&s, &stages, level, false).len(), ROWS.len());
    }

    #[test]
    fn saved_round_trip() {
        let rows = vec![(0xD058_819F, 42.5, 50), (0x072B_3FF4, 100.0, -1)];
        let back = parse_saved(&format_saved(&rows));
        assert_eq!(back, rows);
        assert!(parse_saved("zz 1\n").is_empty());
    }
}
