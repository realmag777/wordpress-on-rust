//! Bad plugin fixture: security lint failed.
#![forbid(unsafe_code)]

use wprust_sdk::prelude::*;

#[derive(Default)]
pub struct Plugin;

fn peek(p: *const u8) -> u8 {
    unsafe { *p }
}

impl wprust_sdk::Plugin for Plugin {
    fn register(&mut self, r: &mut Registrar, _host: &Host) -> PResult<()> {
        r.filter("the_title", |_h, v, _a| { let _ = peek(&0u8); Ok(v) });
        Ok(())
    }
}

wprust_sdk::export_plugin!(Plugin);
