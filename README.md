# 6Weight

Weight stages for PengVIn, with an in-game menu. Your character's body moves through stages, from slim to heavy. You can set it yourself, or let it rise or fall slowly while you play.

6Weight drives the game's own **Weight** body attribute (0–100). Villain Wear's "Weight (Game)" slider and Kerosene's Health & Fitness page use the same attribute, so the body you see is the game's own shape, not a stretched model.

## Features

- **Any number of stages**: 16 by default (Slim, Lean, Fit, Average, Soft, Padded, Chubby, Plump, Round, Heavy, Stout, Fat, Very Fat, Huge, Massive, Immense), adjustable from 2 to 40, spread evenly over Weight 0–100. A `stages.txt` file can set your own names and points (see below).
- **Progression**: *Manual* keeps the weight you choose. *Gain over time* and *Lose over time* move it while you play, at a speed you set in minutes per stage. Time spent in cutscenes, loading screens or the 6Weight menu doesn't count.
- **Body changes**: *Smooth* changes the body one point at a time. *Stage jumps* changes it only when a new stage is reached.
- **In-game menu**: F8, or **D-pad Down + X** on a controller. Both can be rebound to any key, key combo or controller chord (see *Hotkeys*).
- **Gain a stage / Lose a stage**: menu rows that jump straight to the next heavier or lighter stage. There are hotkeys for them too, unbound until you set them.
- **HUD badge** showing the stage, weight and progress to the next stage. A message appears when you reach a new stage (each can be turned off).
- **Per character**: Jason and Lucia each keep their own weight, saved in `.pengvin/data/6Weight/weights.txt`. **Reset** puts back the weight the game had when 6Weight first saw that character.
- Every setting is also in **Pause → Settings → PengVIn → Mods → 6Weight**.

## Menu controls

| | Keyboard | Controller |
|---|---|---|
| Open / close | F8 (rebindable) | D-pad Down + X (rebindable) |
| Move | ↑ ↓ | D-pad ↑ ↓ |
| Change value | ← → | D-pad ← → |
| Big steps | Shift + ← → | LB / RB |
| Select | Enter | A |
| Close | Backspace / Esc | B |

Menu rows: Stage, Gain a stage, Lose a stage, Weight (fine, ±1 or ±5), Progression, Speed, Body changes, Paused, Number of stages, HUD badge, Stage messages, Reset, Close.

## Hotkeys

Open **Pause → Settings → PengVIn → Mods** and find the 6Weight section. Select a hotkey row, then press the new key, key combo (with Ctrl, Shift or Alt) or controller chord. Esc cancels and Backspace clears. Shared bindings are marked `[Conflict]`.

| Hotkey | Default |
|---|---|
| Open / close 6Weight menu | F8 / D-pad Down + X |
| Gain a stage | unbound |
| Lose a stage | unbound |

The menu's bottom line always shows your current open/close binding.

## Install

You need Rust (rustup) and Git. The PengVIn mod crate is fetched from the official PengVIn Radicle repository (`rad:z2K8fticzSEZb5PF9YDFk2GHY3V3b`) when you build.

```sh
git clone <this repo> 6Weight
cd 6Weight
./build.sh ~/path/to/your/mods/folder
```

Then open **PengVIn Launcher → Mods**, switch on **6Weight**, and start the game. A new mod starts switched off.

Without the folder argument, `./build.sh` only builds the package in `dist/6Weight/`. Copy that folder into your mods folder (`title.mods` in `~/.config/PengVIn/config.toml`).

## Custom stages

Copy `stages.example.txt` to `stages.txt` next to `mod.toml` (or into `.pengvin/data/6Weight/`). Each line is `<Weight 0-100> <name>`, and you can add as many lines as you like. While `stages.txt` exists, the *Number of stages* setting is ignored.

```text
0    Slim
30   Average
55   Chubby
75   Heavy
100  Immense
```

## Notes

- Built for title build 1.0.2.1, using the same native hashes as Villain Wear and Kerosene.
- Other characters (model swaps) get the weight on the ped only, and all share one saved weight.
- If the game puts its own weight back (a cutscene, a ped rebuild), 6Weight writes it again within about half a second.
- The log is in `.pengvin/logs/6Weight.log`.

## License

GPL-3.0-or-later.
