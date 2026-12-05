#[path = "../tests/support/probe.rs"]
mod probe;

use std::process::ExitCode;

fn main() -> ExitCode {
    app::configure_shipping(vec![probe::module()]).run()
}
