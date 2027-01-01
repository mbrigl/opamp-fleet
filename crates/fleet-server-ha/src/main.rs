//! `server-ha`: the Server's start and commands ([`fleet_server::program`]) with the stores this
//! program can open (SRV-ha-server-own-crate).

// The one file both programs compile: the calls on the operating system, whose `unsafe` the library
// forbids.
#[path = "../../fleet-server/src/os.rs"]
mod os;

use fleet_server::program::{run, Program};
use fleet_server_ha::shared;

fn main() {
    // Before any other thread starts.
    os::cap_malloc_arenas();
    run(&Program {
        name: "server-ha",
        version: fleet_server_ha::version::current(),
        since_boot: os::since_boot,
        echo_off: os::echo_off,
        open: shared::open,
        verify_audit: Some(shared::verify_audit),
        commands: shared::COMMANDS,
        shared_in: None,
    });
}
