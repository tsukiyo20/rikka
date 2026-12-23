//! Only the stage crosses the session diagnostics boundary.
use crate::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputFailure {
    Permission,
    Display,
    Handshake,
    Capture,
    Injection,
    Transport,
    Ended,
    Worker,
}

#[derive(Debug)]
struct Failure(InputFailure, Error);
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(&self.1, f)
    }
}
impl std::error::Error for Failure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&*self.1)
    }
}

impl InputFailure {
    pub(crate) fn wrap(self) -> impl FnOnce(Error) -> Error {
        move |err| {
            let stage = if self == Self::Injection
                && (err.is::<quinn::ReadError>()
                    || err.is::<quinn::ReadExactError>()
                    || err.is::<quinn::ConnectionError>())
            {
                Self::Transport
            } else {
                self
            };
            Box::new(Failure(stage, err))
        }
    }
    pub fn classify(err: &Error) -> Self {
        err.downcast_ref::<Failure>().map_or(Self::Worker, |e| e.0)
    }
}
