//! Typed live preferences from NVForever's Settings > Code Mods menu.
use nvforever_codemod::config;
use std::cell::Cell;

#[derive(Clone, Copy)]
pub(super) struct Settings {
    pub debug: bool,
    pub custom_trade: bool,
    pub limit: usize,
    pub native: bool,
    pub hub_steps: u64,
    pub replacement_steps: u64,
    pub notice: bool,
    pub regional: bool,
    pub variants: bool,
    pub regional_live: bool,
}

impl Settings {
    const DEFAULT: Self = Self {
        debug: false,
        custom_trade: !cfg!(feature = "debug-proxies"),
        limit: if cfg!(feature = "debug-proxies") {
            1
        } else {
            3
        },
        native: !cfg!(feature = "debug-proxies"),
        hub_steps: 6,
        replacement_steps: 144,
        notice: true,
        regional: !cfg!(feature = "debug-proxies"),
        variants: true,
        regional_live: true,
    };

    fn read() -> Self {
        let d = Self::DEFAULT;
        Self {
            debug: config::get_bool("debug_markers").unwrap_or(d.debug),
            custom_trade: config::get_bool("custom_trade").unwrap_or(d.custom_trade),
            limit: config::get_int("live_party_limit")
                .unwrap_or(d.limit as i64)
                .clamp(1, 4) as usize,
            native: config::get_bool("native_pathing").unwrap_or(d.native),
            hub_steps: (config::get_int("hub_stop_minutes")
                .unwrap_or(60)
                .clamp(0, 120) as u64)
                .div_ceil(10),
            replacement_steps: config::get_int("replacement_hours")
                .unwrap_or(24)
                .clamp(1, 72) as u64
                * 6,
            notice: config::get_bool("missing_map_notice").unwrap_or(d.notice),
            regional: config::get_bool("regional_simulation").unwrap_or(d.regional),
            variants: config::get_bool("faction_variants").unwrap_or(d.variants),
            regional_live: config::get_bool("regional_live").unwrap_or(d.regional_live),
        }
    }
}

thread_local! {
    static CURRENT: Cell<Settings> = const { Cell::new(Settings::DEFAULT) };
}

pub(super) fn reload() {
    CURRENT.set(Settings::read());
}
pub(super) fn get() -> Settings {
    CURRENT.get()
}
