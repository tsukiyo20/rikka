//! macOS experiment. One signed executable; only its child starts NSH.
mod displays;
mod ipc;
mod probe;
mod shell;
pub(crate) use ipc::Proxy;
use rikka_session::Client;
use std::{
    io,
    os::{
        fd::{AsFd, OwnedFd},
        unix::net::UnixStream,
    },
    process::{self, Command, Stdio},
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
};

pub(crate) static CORE: OnceLock<Client> = OnceLock::new();
static UI_PID: AtomicU32 = AtomicU32::new(0);
static EXITING: AtomicBool = AtomicBool::new(false);
const PARENT: &str = "RIKKA_UI_PARENT";

pub fn enter() {
    // NSH restarts the same executable with the original arguments. A fresh
    // launch must not inherit a child role, even if the environment survives.
    // SAFETY: getppid takes no arguments and has no preconditions.
    if let Ok(value) = std::env::var(PARENT)
        && value.parse::<u32>().ok() == Some(unsafe { libc::getppid() } as u32)
    {
        let stream = UnixStream::from(io::stdin().as_fd().try_clone_to_owned().unwrap());
        // Do not leak the command channel to file viewers or update helpers.
        let null = std::fs::File::open("/dev/null").unwrap();
        use std::os::fd::AsRawFd;
        // SAFETY: null is live, and we own stdin before NSH or worker startup.
        assert_eq!(unsafe { libc::dup2(null.as_raw_fd(), 0) }, 0);
        let Ok(proxy) = Proxy::attach(stream) else {
            process::exit(1)
        };
        assert!(crate::CLIENT.set(proxy).is_ok());
        probe::ui();
        return;
    }
    crate::logging::init();
    crate::start_network();
    observe_session(CORE.get().unwrap().clone());
    probe::core();
    shell::run();
    quit()
}

pub(crate) fn can_close() -> bool {
    #[cfg(feature = "release-updates")]
    if crate::updates::progress::busy().is_some() {
        return false;
    }
    true
}

// The native drag ticket owns a live focus check and stays in the Core.
// No callbacks or input data cross the UI boundary.
fn observe_session(mut client: Client) {
    thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut started = 0;
        while let Some(flights) = rt.block_on(client.native_flights(started)) {
            for (number, ticket, paths) in flights {
                started = started.max(number);
                crate::pages::files::native_drag::track(ticket, paths);
            }
        }
    });
}

fn quit() -> ! {
    if !EXITING.swap(true, Ordering::AcqRel) {
        CORE.get().unwrap().stop();
        process::exit(0)
    }
    loop {
        thread::park()
    }
}

// Called on AppKit's main thread. The waiter reaps the child even on a crash.
fn open() -> io::Result<()> {
    use objc2_app_kit::NSRunningApplication;
    let pid = UI_PID.load(Ordering::Acquire);
    if pid != 0 {
        if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid as i32)
        {
            app.activateWithOptions(objc2_app_kit::NSApplicationActivationOptions::empty());
        }
        return Ok(());
    }
    let (parent, child) = UnixStream::pair()?;
    let mut cmd = Command::new(std::env::current_exe()?);
    if probe::RESTART.swap(false, Ordering::AcqRel) {
        cmd.env("P1_RESTART", "1");
    }
    let mut child = cmd
        .env(PARENT, process::id().to_string())
        .stdin(Stdio::from(OwnedFd::from(child)))
        .spawn()?;
    let pid = child.id();
    UI_PID.store(pid, Ordering::Release);
    thread::spawn(move || {
        let _ = child.wait();
        UI_PID.store(0, Ordering::Release);
    });
    ipc::serve(parent, CORE.get().unwrap().clone())
}

fn open_or_log() {
    if let Err(e) = open() {
        tracing::error!(error=%e,"cannot open Rikka UI");
    }
}
