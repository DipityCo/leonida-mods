# Developing standout-customs

For using the mod, see the [README](README.md).

## Build and install

From the repository's root, on macOS or Linux:

```sh
cargo build-win --release -p standout-customs
cp target/x86_64-pc-windows-msvc/release/standout_customs.dll "<game>/plugins/standout_customs.asi"
```

This needs `cargo-xwin` and the VISE submodule; see the [main README](../../README.md#building). On Windows, run `cargo build --release -p standout-customs` instead and take the DLL from `target/release`.

Add `--features debug-tools` for the **testing build**. It counts every standout as discovered, has the [debug tools](#debug-tools) below, and keeps its files in `<game>/standout-customs/`.

Two things only work on game build 1.0.2.1:

- `src/shop.rs` hooks two natives. On any other build, shops still turn some standouts away, and the parts their repair takes off don't go back on.
- `src/props.rs` changes one flag in the game's memory. On any other build, loose props that are gone, such as the Gravekeeper's skull, may not come back while you look through kits.

[release-plz](https://release-plz.dev) handles releases. Once `main` has a `feat` or `fix` commit, it opens a pull request with the next version and changelog, written from the commit messages. Merge it, and GitHub puts a zip with the normal build in a draft release for you to publish.

To have others test a version first, run the [release candidate workflow](https://github.com/DipityCo/leonida-mods/actions/workflows/release-candidate.yml) on that pull request's branch (`release-plz-…`). It publishes the same zip as a pre-release, `-rc.1`, then `-rc.2` and so on.

## How it works

1. **At a mod shop:** VISE sends an event (`vise:vehicle_shop`) when the shop's garage door opens for a car. The mod then goes through the standouts that shop can sell for that car.
2. **Discovered or not:** a standout counts as discovered once the game's compendium has its kit item.
3. **For sale:** for each one discovered, the mod calls `VISE::_VEHICLE_KIT_ADD` with the car, shop, name, description and parts. From there the game lists, prices and fits the kit like its own.

`vise.log` says when a kit goes on sale, when it doesn't because you haven't discovered the standout, or why VISE refused it.

A few things to know:

- A kit has all of the look's parts, even the ones a stock car has. That way it looks right on a car that has another kit. Only the tracker is left out. A look without loose props gets the game's own parts for none, so that those of another look come off.
- The mod unlocks no parts. A kit with a locked part is added, but the shop says "Sold Out".
- The game takes some parts off again when the car leaves the shop or a save is loaded. A kit with one of those isn't shown as applied later. Which parts can be left out is still open; see [Car report](#car-report).
- VISE can't remove a kit once it's added. If you load a save from before a standout was discovered, its kit is still for sale until you restart the game.
- All mods together can add only 256 items, so the mod adds a car's kits when that car gets to its shop, not all at startup.

## Add or change a standout

Three files are named `standouts.toml`. They have the same format, explained at the top of the built-in list:

| Called here | Where | What it's for |
|---|---|---|
| **Built-in list** | `mods/standout-customs/standouts.toml` | Compiled into the mod |
| **Test list** | `<game>/standout-customs/standouts.toml` | You write it, to try changes without a rebuild. Only the testing build reads it, at startup and on **Ctrl+Shift+L** |
| **Dumped list** | `<game>/standout-customs/dump/standouts.toml` | Written by the [dump](#dump): every standout in use, with the game's own shops and parts |

With the testing build:

1. Write the standout's block in the test list. For now, `shop` can be any shop and `parts` any one part. VISE's own menu shows the hashes for `preset`: under **Vehicle Spawner → Live Preset Catalog**, scan your current vehicle, and pick one to put it on the car. `kit` needs the preset's name in the game's files, which these tools don't show.
2. Press **Ctrl+Shift+L** to load the test list, then **Ctrl+Shift+J** to dump. Once a message says it's done, the dumped list has the real shop and parts.
3. Copy the dumped list over the test list, press **Ctrl+Shift+L** and try the kit at its shop. If the shop still shows the old one, leave, get out of the car and back in.
4. To build it in, copy the dumped list over the built-in list and run `cargo test -p standout-customs`, which checks every block.
5. Delete the test list, or its standouts keep replacing the built-in ones with the same preset.
6. Try the normal build on a save where the standout is discovered. The testing build never uses `kit`, so a wrong one only shows here: the look is never for sale.

`CARS.md` lists the cars and which have been checked in game.

## Debug tools

Only the testing build has these.

| Key | Tool |
|---|---|
| Ctrl+Shift+L | Load the test list again |
| Ctrl+Shift+J | Dump |
| Ctrl+Shift+D | Car report |

### Dump

Works out the shop and parts of every standout in use from the game's own tables, the way the game does (`src/dump/standouts.rs`). Load the story first; you can keep playing while it runs. `vise.log` lists what changed and any standout it couldn't find, which stays as it was.

It writes the dumped list and, next to it, `tables.txt`, the data it came from. It only runs on game build 1.0.2.1, because it reads fixed addresses.

To check the built-in list against a saved `tables.txt` without the game:

```sh
TABLES=<full path to tables.txt> cargo test -p standout-customs --features debug-tools -- --ignored
```

### Car report

Saves what the game says about the car you're in to `<game>/standout-customs/car-<time>.txt`: its parts, slots, presets and the closest standout. If the car has nearly all of that standout's look, the report lists the parts that are missing or extra.

Use it to find the parts a kit can do without:

1. Put a look on the car with its kit or VISE's menu.
2. Leave the shop, drive a bit and make a report. Then save, load and make another.
3. Look for the parts the car `lacks` in either one: the game took those off. Remove them from the look's block in the test list, press **Ctrl+Shift+L** and buy the kit again. Check that it stays applied and still looks right.

To leave them out for good, skip their slots in `src/kits.rs`, as it does for the tracker. Removing them from the built-in list doesn't last, because the next dump puts them back.
