//! Minimal VISE plugin: logs on load, every ~5 seconds, and on unload.
//!
//! Build for Windows and install as an .asi:
//!   cargo build-win --release -p vise --features log --example hello
//!   cp target/x86_64-pc-windows-msvc/release/examples/hello.dll <game>/plugins/hello.asi

use vise::{Host, NativeInvoker, Plugin, PluginInfo};

struct Hello {
    elapsed: f64,
}

impl Plugin for Hello {
    const INFO: PluginInfo = PluginInfo::new("Hello", env!("CARGO_PKG_VERSION"), "leonida-mods");

    fn init(_: Host) -> vise::Result<Self> {
        log::info!("Hello from Rust!");
        Ok(Hello { elapsed: 0.0 })
    }

    fn tick(&mut self, _: NativeInvoker<'_>, dt_seconds: f64) -> vise::Result<()> {
        self.elapsed += dt_seconds;
        if self.elapsed >= 5.0 {
            self.elapsed = 0.0;
            log::info!("Hello is still running");
        }
        Ok(())
    }

    fn shutdown(&mut self, _: Host) {
        log::info!("Goodbye from Rust!");
    }
}

vise::plugin!(Hello);
