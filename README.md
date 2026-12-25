# Launch Control for PengVIn (Linux)

Launch control for cars in GTA VI's story mode, in **PengVIn on Linux**. It locks the revs at whatever rpm you set, and launches when you let go of the handbrake.

> **New, and not tried in the real game on Linux yet.** It has been tried in a pretend game, with the finished file.

## Install

Close the game, open a terminal (**Konsole** on KDE and the Steam Deck's desktop) and paste this:

```sh
curl -fsSL https://raw.githubusercontent.com/OGShotz/pengvin-launch-control/main/install.sh | bash
```

It needs no password. Then start the game and drive.

- **Update:** the same line again.
- **Remove:** `curl -fsSL https://raw.githubusercontent.com/OGShotz/pengvin-launch-control/main/install.sh | bash -s -- --remove`

You need PengVIn 0.3.0 or newer, GTA VI 1.0.2.1 and a Linux with glibc 2.35 or newer (Ubuntu 22.04, Fedora 36, current Arch or SteamOS).

## In the game

1. Stop, and hold the **handbrake, brake and gas** together for a moment. The revs lock, and a small panel shows the rpm.
2. Let go of the brake. Keep the gas and the handbrake.
3. **D-pad right** raises the rpm and **D-pad left** lowers it, 500 at a time. Hold it to go on. On a keyboard: the right and left arrow keys. It goes from just above idle up to the redline, and each car keeps its own.
4. **Let go of the handbrake** to launch.

While the tyres spin the gas is eased, until second gear. It learns each car's first gear the first few times you pull away. It also shows your 0-60 mph and quarter mile times.

Switches for the mod and its panel: **Settings > PengVIn > Mods > Launch Control**.

The handbrake and gas alone still rev freely, and brake and gas still make a burnout. Cars with one gear, such as electric ones, are left alone.

If it doesn't work, open an [issue](../../issues) with the mod's log from `<your mods folder>/.pengvin/logs/`.

## Versions

- **2.1.1:** one press is 500 rpm.
- **2.1.0:** 2.0.0 never started on Linux: it took every car for something else. Fixed. The revs are now held from inside the game's gearbox update too, and there are switches in the settings.
- **2.0.0:** the first one.

## How it is made

`src/launch.luau` decides what happens and draws the panel. `src/engine.rs` opens the clutch and holds the engine's speed, and `src/hook.rs` keeps it there from inside the game's own gearbox update. `src/vise.rs` is the same engine part as a plugin for VISE on Windows, which runs the script itself: `cargo build --release --lib --no-default-features` makes it.

`cargo build --release` makes `liblaunchcontrol.so`, and `cargo test` drives a car in a pretend game.

## Licence and credits

GPL-3.0-or-later ([LICENSE](LICENSE)). It uses:

- where the game keeps a car's engine, gearbox and pedals, and how to hold the revs: [Kerosene](https://github.com/ACDevkit/Kerosene)'s drivetrain, MIT ([LICENSE-Kerosene.txt](LICENSE-Kerosene.txt)), which credits VIper's vehicle research
- how to hold a car from inside its gearbox update, and how to tell the player's car there: Manual 6 by jackonick / [Villain-GH](https://github.com/Villain-GH/victory-mods), from the PengVIn community mods, GPL-3.0-or-later
- [PengVIn](https://github.com/bit-twins/PengVIn-for-RDNA1)'s mod interface (`pengvin-mod`), GPL-3.0-or-later
- [VISE](https://github.com/letilav0/VISE)'s description of the script functions and its plugin interface, MIT, Copyright 2026 letilav0
- [Luau](https://github.com/luau-lang/luau) (MIT) through [mlua](https://github.com/mlua-rs/mlua) (MIT)

Not affiliated with Rockstar Games or Take-Two Interactive.
