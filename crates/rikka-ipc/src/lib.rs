//! Local control protocol. Keep the standalone binary independent of NSH and the session.
mod transport;
pub use transport::{Server, clear_stale_endpoint, request};

use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Status,
    List,
    Switch { name: String, allow_inputs: bool },
    Pause,
    Resume,
    LockAll,
}

pub type Reply = Result<serde_json::Value, String>;
