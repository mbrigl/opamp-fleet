//! The tests of the fleet that open a database (SRV-ha-server-own-crate §9), by the context of the
//! fleet they test. What they share with the tests of `fleet-server` is its feature `testing`.

mod delivery;
mod ownership;
mod placement;
mod rollout;
mod session;
mod views;
