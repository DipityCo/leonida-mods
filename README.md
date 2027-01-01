# leonida-mods

Rust mods for GTA VI, built on [VISE](https://github.com/letilav0/VISE) (VI Script Extender).

They are for offline, single-player use only, and you need your own legal copy of the game. This project isn't affiliated with Rockstar Games or Take-Two Interactive.

## Crates

| Crate | What it is |
| --- | --- |
| `crates/vise-sys` | Raw FFI bindings for `vise.h` (VISE SDK 0.9.0, C ABI 1.10). Struct layouts are checked at compile time against those of the C header (`src/layout.rs`). |
| `crates/vise` | Safe wrapper. It covers the `Plugin` trait and the `plugin!` export macro, key presses and overlay drawing for plugins that implement `KeyboardPlugin` or `HudPlugin` (the macro finds them; a panic in a callback stops the plugin, not the game), logging prefixed with the plugin's name (`Host::log`, or with the `log` feature the [`log`](https://docs.rs/log) crate's macros, from any thread or detour), `Capability` queries, native calls through the `NativeInvoker` that only `Plugin::tick` gets (`NativeInvoker::call`; a call from a key handler or another thread doesn't compile), native-handler hooks (`native_hook!`, `Host::hook`), both checked by the compiler against the native's signature, so neither needs `unsafe`, direct calls to a game handler from inside a detour, where there is no `NativeInvoker` (`Host::handler`, `HookedCall::call`, with a result buffer sized and aligned as VISE's own), VISE's events (`Host::subscribe` to an `EventInbox`), plain function hooks, the game's executable (`Host::game_executable`), checked but `unsafe` memory reads (`vise::memory`), an `Inbox` and a never-blocking `Shared` value for passing data between detours and `tick`, VISE's text labels (`NativeInvoker::set_text_label`, `clear_text_label`, `text_label`), Full Kits of a mod's own (`NativeInvoker::add_vehicle_kit`) and the event for a vehicle at a mod shop (`VehicleShopVisit`), both from VISE v1.1.0 on, `Hotkey`s on named `Key`s and `joaat`. With the `testing` feature, `vise::testing::FakeGame` stands in for the game, so that tests can run code that calls natives. A `Host` can be kept anywhere, a `static` for a detour included: once the plugin has been shut down its calls fail instead of reaching VISE's table. `Error::context` says what failed and keeps the kind of failure (`Error::root`). Everything else is reachable through `Host::with_raw` and `vise::sys`. Two modules hold game knowledge, reverse-engineered rather than part of VISE's plugin interface and tied to a game build. `vise::natives` (default feature `natives`) has every native in VISE's catalog (6,829 for 1.0.2.1) as a `vise::Native`: name, hash and binary-verified handler address, by namespace (`vise::natives::VEHICLE::_GET_MOD_ITEMS_FOR_SLOT`). The ones in `crates/vise/natives/signatures.txt` also have their signature, as a type: `Native<fn(NativeHandle, u32) -> u32>`. The others are `Untyped`, and need one from you (`unsafe`, `Native::with_signature`) before they can be called or hooked. `build.rs` compiles the module from VISE's own catalog (`profiles/natives.<build>.json` in the submodule), and those signatures, checking both as it reads them. `vise::rage` has the managed script arrays (`scrArray`) that natives return, read and rewritten in place without `unsafe`. In a signature, `In<Array>` is a `scrArray*` and `Out<Array>` a `scrArray**` out-argument. A caller passes an `OutArray` for the latter and gets a copy of the list (an `ArrayCopy`); a hook is given a `LiveArray`, which doesn't compile if it is used after the game may have freed the list. Making one from a bare address is `unsafe`, since an address alone can't prove it is a live game array, and `StatId` for the `STAT_ID_*` natives (`NativeInvoker::stat_bool`, `stat_i32` and `stat_f32` read one). |

## Mods

| Mod | What it does |
| --- | --- |
| [`mods/standout-customs`](mods/standout-customs/README.md) | Sells the looks of standout vehicles you've discovered as Full Kits at mod shops. |

New mods go in `mods/<name>` as `cdylib` crates and are picked up by the workspace automatically.

## Writing a mod

```rust
use vise::{Host, Plugin, PluginInfo};

struct Hello;

impl Plugin for Hello {
    const INFO: PluginInfo = PluginInfo::new("Hello", "0.1.0", "me");

    fn init(_: Host) -> vise::Result<Self> {
        log::info!("Hello from {}!", "Rust"); // "Hello: Hello from Rust!"
        Ok(Hello)
    }
}

vise::plugin!(Hello);
```

The crate must be a `cdylib`, with these dependencies:

```toml
[dependencies]
vise = { workspace = true, features = ["log"] }
log.workspace = true
```

The `log` feature sends `log`'s macros to `vise.log`, with nothing to set up. VISE leaves out lines below `log_level` in the `[vise]` section of `vise.ini`, which is `info` by default and applies to every plugin; set it to `debug` or `trace` and restart the game to see those too. A mod can make itself quieter with `log::set_max_level`.

See `crates/vise/examples/hello.rs`.

Natives can be called only on the game's script thread, during the plugin's tick. `tick` gets a `NativeInvoker`, and native calls are methods on it:

```rust
fn tick(&mut self, natives: NativeInvoker<'_>, _: f64) -> vise::Result<()> {
    if let Some(ped) = natives.call(PLAYER::PLAYER_PED_ID, ())? {
        // `ped` is a `NativeHandle`; the arguments and the result have the native's own types.
    }
    Ok(())
}
```

An error returned from `tick`, or a panic in one of the plugin's callbacks, is logged and stops the mod. A panic in a hook isn't logged (`NativeHook::take_panic` has it), and the call goes on to the game.

It's the plugin's `Host` with two compile-time rules: it can't be kept after the tick, and it can't be used on another thread. So a native call in the wrong place doesn't compile. A key handler gets only a `Host`: note there what to do, and do it in the next tick (`NativeInvoker`'s docs have an example). A hook doesn't get one either: it runs on the script thread, but VISE accepts native calls only during the tick. Its `HookedCall` runs the game's handlers instead.

A native whose signature the catalog doesn't have yet is given one once, and used like the rest from then on:

```rust
// SAFETY: a handle in, a float out (VISE's docs/natives-verified-1.0.2.1.md).
const GET_ENTITY_SPEED: Native<fn(NativeHandle) -> f32> =
    unsafe { ENTITY::GET_ENTITY_SPEED.with_signature() };
```

To add one for every mod, write it in `crates/vise/natives/signatures.txt`, which says what belongs there.

## Building

VISE is a git submodule, in `crates/vise/vendor/VISE`: the build reads its list of the game's natives. Get it with the repository (`git clone --recurse-submodules`) or afterwards:

```sh
git submodule update --init
```

VISE plugins are Windows x64 DLLs with the extension changed to `.asi`, on Windows and on Linux with Wine or Proton. VISE's native Linux build loads `.so` files instead (see below).

- **On macOS or Linux**, install [cargo-xwin](https://github.com/rust-cross/cargo-xwin), then run:
  ```sh
  cargo build-win --release -p vise --features log --example hello
  # -> target/x86_64-pc-windows-msvc/release/examples/hello.dll
  ```
- **On Windows**, run `cargo build --release -p vise --features log --example hello`. The DLL is then in `target/release/examples`.

On Windows, the DLL needs Microsoft's Visual C++ runtime (`VCRUNTIME140.dll`), which most PCs have. Wine and Proton have their own.

Copy the DLL into the game's plugin folder and rename it to `hello.asi`.
On Windows, you can also load it with the SDK's offline host:
`vise-sdk-host.exe C:\abs\path\hello.asi`.

For VISE's native Linux build (`libvise_core.so`), build with [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild), `cargo zigbuild --release --target x86_64-unknown-linux-gnu` (or `cargo build` on Linux) and copy the `.so` into the plugin folder as it is. `vise` compiles for it, but nothing here has been run on it yet. That VISE has no hooks (as of 1.1.0), so `native_hook!` hooks fail to install there, and it can't add vehicle kits, so standout-customs can't run.

`cargo test` runs the plugin lifecycle against a fake in-process host and runs on any OS.

## Updating VISE

Check out the new release in the submodule, then stage it:

```sh
cd crates/vise/vendor/VISE
git fetch --depth 1 origin tag <version>
git checkout <version>
cd -
git add crates/vise/vendor/VISE
```

**For a new game build,** also point `CATALOG` in `crates/vise/build.rs`, and `include` in `crates/vise/Cargo.toml`, at the new `profiles/natives.<build>.json`. The build fails if that file is malformed (a name that is not `NAMESPACE::NAME`, a name listed twice, a hash or handler address out of range), or if `signatures.txt` names a native it lacks; check that the signatures still hold for the new build.

Every `Native` carries its build, and `Host::hook` and `Host::handler` refuse a game build other than the catalog's.

**If `sdk/include/vise.h` changed,** update `src/lib.rs` in `vise-sys` to match it, and regenerate the `offsetof`/`sizeof` asserts in `src/layout.rs` from a clang dump of the header.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your option.

VISE itself, in the submodule, is under the MIT license, and so is its header, which the bindings in `vise-sys` follow (`crates/vise-sys/LICENSE-VISE`).
