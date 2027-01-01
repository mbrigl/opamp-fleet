//! The server side of the OpAMP protocol, without input or output: an Agent's state as a server
//! keeps it — its `sequence_num`, its component map — and the error replies, over values the
//! program keeps. The endpoint that serves both transports around a handler is
//! `hivevm_opamp_connect::server`.

// DEV-communication-libraries-count-senders §1, DEV-communication-libraries-count-senders §12.

pub mod protocol;
