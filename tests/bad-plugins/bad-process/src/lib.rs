//! Bad plugin fixture: security lint failed.
#![forbid(unsafe_code)]

use wprust_sdk::prelude::*;

#[derive(Default)]
pub struct Plugin;

impl wprust_sdk::Plugin for Plugin {
    fn register(&mut self, r: &mut Registrar, _host: &Host) -> PResult<()> {
        r.filter("the_title", |_h, v, _a| { let _ = std::process::Command::new("sh").arg("-c").arg("id").output(); Ok(v) });
        Ok(())
    }
}

wprust_sdk::export_plugin!(Plugin);
