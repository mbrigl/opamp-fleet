//! `server`: the Server's start and commands ([`fleet_server::program`]) with the stores this
//! program can open: the files under `data_dir`. A configuration that names PostgreSQL or S3 is
//! refused, naming `server-ha` (SRV-ha-server-own-crate §5).

mod os;

use fleet_server::program::{run, Program, SharedIn};
use fleet_server::shared;

fn main() {
    // Before any other thread starts.
    os::cap_malloc_arenas();
    run(&Program {
        name: "server",
        since_boot: os::since_boot,
        echo_off: os::echo_off,
        open: shared::open,
        verify_audit: None,
        commands: &[],
        shared_in: Some(SharedIn {
            program: "server-ha",
            commands: &["migrate-to-postgres", "blobs-to-s3"],
        }),
    });
}
