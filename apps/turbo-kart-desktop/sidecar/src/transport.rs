//! The local channel to main. Linux/macOS: a Unix domain socket in a private
//! directory main created (`--endpoint <path>`). Windows: this process's own
//! stdin and stdout (`--endpoint stdio`), private single-instance pipes main
//! connected before this process existed. Nothing listens, so there is no name
//! another user, process or computer could open (E7-WINDOWS-1-PIPE-SECURITY.md,
//! option B). Requests arrive on stdin after the session-key line; responses and
//! events leave on stdout; stderr carries log lines only.

use tokio::io::{AsyncRead, AsyncWrite};

pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin + 'static {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin + 'static> Stream for T {}

/// The endpoint that means "this process's stdin and stdout".
pub const STDIO: &str = "stdio";

pub async fn connect(endpoint: &str) -> std::io::Result<Box<dyn Stream>> {
    if endpoint == STDIO {
        // tokio reads through std's shared stdin buffer, which main.rs used for the key line: no byte is lost.
        return Ok(Box::new(tokio::io::join(tokio::io::stdin(), tokio::io::stdout())));
    }
    #[cfg(unix)]
    return Ok(Box::new(tokio::net::UnixStream::connect(endpoint).await?));
    #[cfg(not(unix))]
    Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "only the stdio endpoint exists on this platform"))
}
