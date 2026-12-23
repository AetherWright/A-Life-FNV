//! The two helpers only own virtual party projections. Only the original mod may send
//! commands and only for the slots assigned to the compiled package.
#![cfg(target_arch = "wasm32")]
use alife_traffic::{self as fleet, Request, CORE, RPC};
use nvforever_codemod::{
    events, export_codemod_v03,
    types::{Error, ErrorCode},
    v03::{mod_interop, CodeModV03},
    Event,
};

struct Worker;
impl CodeModV03 for Worker {
    fn init() -> Result<(), String> {
        for kind in [events::Kind::GameLoaded, events::Kind::NewGame] {
            events::subscribe(events::Filter {
                kind,
                subject: None,
                form: None,
            })
            .map_err(|e| e.message)?;
        }
        mod_interop::export_function(RPC, "A-Life v1 projection commands (JSON)")
            .map_err(|e| e.message)
    }
    fn on_event(event: Event) {
        if matches!(event, Event::GameLoaded | Event::NewGame) {
            if cfg!(feature = "debug-proxies") {
                fleet::clear();
            } else {
                fleet::sync_window(Vec::new(), 0);
            }
        }
    }
    fn on_interop_call(caller: &str, name: &str, bytes: &[u8]) -> Result<Vec<u8>, Error> {
        let denied = || Error {
            code: ErrorCode::Denied,
            message: "Invalid traffic owner".into(),
        };
        if caller != CORE || name != RPC {
            return Err(denied());
        }
        let request: Request = fleet::decode(bytes).map_err(|message| Error {
            code: ErrorCode::InvalidArg,
            message,
        })?;
        if !request.check(env!("CARGO_PKG_NAME")) {
            return Err(denied());
        }
        let failed = |message| Error {
            code: ErrorCode::Failed,
            message,
        };
        let reply = fleet::apply(&fleet::snapshots(), request).map_err(failed)?;
        fleet::encode(&reply).map_err(failed)
    }
}
export_codemod_v03!(Worker);
