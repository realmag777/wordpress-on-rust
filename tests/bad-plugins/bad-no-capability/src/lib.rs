//! Bad plugin fixture: capability.
#![forbid(unsafe_code)]

use wprust_sdk::prelude::*;

#[derive(Default)]
pub struct Plugin;

impl wprust_sdk::Plugin for Plugin {
    fn register(&mut self, r: &mut Registrar, _host: &Host) -> PResult<()> {
        r.route("dump", "GET", "/dump", |_h, _r| Ok(Response::text(200, "x")));
        Ok(())
    }
}

wprust_sdk::export_plugin!(Plugin);
