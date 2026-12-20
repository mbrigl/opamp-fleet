//! `server`: the Server's start and commands ([`fleet_server::program`]) with the stores this
//! program can open.

mod os;

use fleet_server::program::{run, Program};
use fleet_server::shared;

fn main() {
    // Before any other thread starts.
    os::cap_malloc_arenas();
    run(&Program {
        name: "server",
        since_boot: os::since_boot,
        echo_off: os::echo_off,
        open: shared::open,
        verify_audit: shared::verify_audit,
        commands: shared::COMMANDS,
    });
}
