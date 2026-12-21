//! The last command the Server gave an Agent, and what became of it (opamp-spec v0.21.0, *Command
//! Status Reporting*).
//!
//! The Server gives each command an identifier, a UUID v7, that the Agent copies into each status
//! it reports. It keeps one command per Agent, the last: a request replaces it, and a status whose
//! identifier is not that one's changes nothing. `Queued` and `Sent` are the Server's own; the
//! rest are what the Agent reported. Nothing is sent again whose status did not arrive.

use hivevm_opamp::proto::{CommandStatus, CommandStatuses};

/// What the command asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandKind {
    /// Restart the Agent's Managed Process.
    Restart,
}

impl CommandKind {
    /// Its name, as the REST API shows it and an adapter stores it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            CommandKind::Restart => "restart",
        }
    }

    /// The kind of `name`, `None` for a name no kind has.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        (name == "restart").then_some(CommandKind::Restart)
    }
}

/// Where the command stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandState {
    /// Asked by an operator, not yet handed to a connection of the Agent.
    Queued,
    /// Handed to the Agent's connection: pushed over WebSocket, or taken by a poll over HTTP.
    Sent,
    /// The Agent reported that it runs it.
    Executing,
    /// The Agent reported it done; for a restart, its process runs again.
    Completed,
    /// The Agent reported that it failed.
    Failed,
    /// The Agent reported that it cannot run it.
    Unsupported,
}

impl CommandState {
    /// Its name, as the REST API shows it and an adapter stores it.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            CommandState::Queued => "queued",
            CommandState::Sent => "sent",
            CommandState::Executing => "executing",
            CommandState::Completed => "completed",
            CommandState::Failed => "failed",
            CommandState::Unsupported => "unsupported",
        }
    }

    /// The state of `name`, `None` for a name no state has.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        [
            CommandState::Queued,
            CommandState::Sent,
            CommandState::Executing,
            CommandState::Completed,
            CommandState::Failed,
            CommandState::Unsupported,
        ]
        .into_iter()
        .find(|state| state.as_str() == name)
    }

    /// Whether the command has ended: nothing the Agent reports of it after this moves it.
    #[must_use]
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            CommandState::Completed | CommandState::Failed | CommandState::Unsupported
        )
    }

    /// The state an Agent's report names, `None` for `UNSET` or a value the Baseline does not name.
    #[must_use]
    pub fn reported(status: i32) -> Option<Self> {
        match CommandStatuses::try_from(status).ok()? {
            CommandStatuses::Executing => Some(CommandState::Executing),
            CommandStatuses::Completed => Some(CommandState::Completed),
            CommandStatuses::Failed => Some(CommandState::Failed),
            CommandStatuses::Unsupported => Some(CommandState::Unsupported),
            CommandStatuses::Unset => None,
        }
    }
}

/// The last command of one Agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastCommand {
    /// Its identifier, a UUID v7 in its hyphenated form; on the wire its 16 bytes.
    pub id: String,
    pub kind: CommandKind,
    pub state: CommandState,
    /// The reason the Agent gave with `Failed` or `Unsupported`; empty otherwise.
    pub error: String,
    /// When it reached its state, in milliseconds since the Unix epoch.
    pub at_ms: u64,
}

impl LastCommand {
    /// A command of `kind` an operator asked for at `now_ms`, with a fresh identifier.
    #[must_use]
    pub fn queued(kind: CommandKind, now_ms: u64) -> Self {
        LastCommand {
            id: uuid::Uuid::now_v7().hyphenated().to_string(),
            kind,
            state: CommandState::Queued,
            error: String::new(),
            at_ms: now_ms,
        }
    }

    /// Its identifier as the wire carries it, the UUID's 16 bytes; empty for one that is no UUID.
    #[must_use]
    pub fn wire_id(&self) -> Vec<u8> {
        uuid::Uuid::parse_str(&self.id)
            .map(|id| id.as_bytes().to_vec())
            .unwrap_or_default()
    }

    /// Whether `status` is one the Agent reported of this command, by its identifier: whatever it
    /// moves, it tells that the Agent received the command. `UNSET` names no state, and tells
    /// nothing.
    #[must_use]
    pub fn is_named_by(&self, status: &CommandStatus) -> bool {
        let id = self.wire_id();
        !id.is_empty() && status.command_id == id && CommandState::reported(status.status).is_some()
    }

    /// Takes up a status the Agent reported at `now_ms`. Answers whether it moved the command: a
    /// status of another command, one that names no state, or one of a command that has ended
    /// moves nothing.
    pub fn take_up(&mut self, status: &CommandStatus, now_ms: u64) -> bool {
        let Some(state) = CommandState::reported(status.status) else {
            return false;
        };
        if status.command_id != self.wire_id() || self.state.is_terminal() || self.state == state {
            return false;
        }
        self.state = state;
        self.error = if matches!(state, CommandState::Failed | CommandState::Unsupported) {
            status.error_message.clone()
        } else {
            String::new()
        };
        self.at_ms = now_ms;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hivevm_opamp::proto::CommandType;

    fn status(command: &LastCommand, state: CommandStatuses, error: &str) -> CommandStatus {
        CommandStatus {
            command_id: command.wire_id(),
            r#type: CommandType::Restart as i32,
            status: state as i32,
            error_message: error.to_string(),
        }
    }

    #[test]
    fn a_command_moves_by_the_statuses_of_its_own_identifier_until_it_ends() {
        let mut command = LastCommand::queued(CommandKind::Restart, 1);
        assert_eq!(command.wire_id().len(), 16);
        assert!(command.take_up(&status(&command, CommandStatuses::Executing, ""), 2));
        assert_eq!((command.state, command.at_ms), (CommandState::Executing, 2));

        let other = LastCommand::queued(CommandKind::Restart, 1);
        assert!(!command.take_up(&status(&other, CommandStatuses::Failed, "no"), 3));
        assert_eq!(
            command.state,
            CommandState::Executing,
            "another command's status"
        );

        assert!(command.take_up(
            &status(&command, CommandStatuses::Failed, "it did not start"),
            4
        ));
        assert_eq!(command.error, "it did not start");
        assert!(
            !command.take_up(&status(&command, CommandStatuses::Completed, ""), 5),
            "an ended command stays as it ended"
        );
        assert!(!command.take_up(&status(&command, CommandStatuses::Unset, ""), 6));

        let mut refused = LastCommand::queued(CommandKind::Restart, 1);
        assert!(refused.take_up(
            &status(&refused, CommandStatuses::Unsupported, "no restart here"),
            7
        ));
        assert_eq!(
            (refused.state, refused.error.as_str(), refused.at_ms),
            (CommandState::Unsupported, "no restart here", 7)
        );
    }

    #[test]
    fn every_state_reads_back_from_its_name() {
        for state in [
            CommandState::Queued,
            CommandState::Sent,
            CommandState::Executing,
            CommandState::Completed,
            CommandState::Failed,
            CommandState::Unsupported,
        ] {
            assert_eq!(CommandState::parse(state.as_str()), Some(state));
        }
        assert_eq!(CommandKind::parse("restart"), Some(CommandKind::Restart));
        assert_eq!(CommandState::parse("done"), None);
    }
}
