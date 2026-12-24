#[cfg(windows)]
mod job;
#[cfg(windows)]
mod quota;
#[cfg(windows)]
mod supervisor;

#[cfg(windows)]
fn main() -> std::io::Result<()> {
    supervisor::run()
}

#[cfg(not(windows))]
fn main() -> std::io::Result<()> {
    Err(std::io::Error::other("the supervisor requires Windows Job Objects"))
}
