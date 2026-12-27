//! Messages between the outer helper and a holder: JSON on a sequenced socket pair, each with at
//! most one descriptor. The holder says `Ready` first and answers every message with its number,
//! in order, so an answer that comes late is told from the next one.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::time::Instant;

const MAX_MESSAGE: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Message {
    /// The holder runs and listens.
    Ready,
    /// Name the attached controller node `/dev/<node>`.
    Show {
        node: String,
    },
    Hide {
        node: String,
    },
    /// Start the program in `cwd` with these variables; Flatpak drops some of them.
    Start {
        cwd: String,
        env: BTreeMap<String, String>,
    },
    /// The Steam core's starter: its process id and start time, as its own sandbox counts them.
    Link {
        pid: u32,
        start: u64,
    },
    /// Asks the starter for a connection to the session's bus.
    Connect,
    /// Make and lock what the Steam core sees beside its mounts.
    View {
        view: mygs_store_steam::flatpak::SteamView,
    },
    /// End the program, as TERM does.
    Stop,
    Done,
    Failed {
        error: String,
    },
}

pub fn pair() -> Result<(OwnedFd, OwnedFd)> {
    let mut fds = [-1; 2];
    let rc = unsafe {
        libc::socketpair(
            libc::AF_UNIX,
            libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC,
            0,
            fds.as_mut_ptr(),
        )
    };
    ensure!(
        rc == 0,
        "holder socket: {}",
        std::io::Error::last_os_error()
    );
    Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

#[derive(Serialize, Deserialize)]
struct Numbered {
    number: u64,
    message: Message,
}

/// Room for one descriptor's control message, aligned for its header.
type Control = [u64; 4];
const FD_BYTES: u32 = std::mem::size_of::<libc::c_int>() as u32;

/// `flags`: `MSG_DONTWAIT` for a sender that must not wait for room.
pub fn send(
    socket: &OwnedFd,
    number: u64,
    message: &Message,
    attached: Option<BorrowedFd>,
    flags: libc::c_int,
) -> std::io::Result<()> {
    let message = message.clone();
    let mut data = serde_json::to_vec(&Numbered { number, message })?;
    if data.len() > MAX_MESSAGE {
        return Err(std::io::Error::other("holder message is too long"));
    }
    let mut part = libc::iovec {
        iov_base: data.as_mut_ptr().cast(),
        iov_len: data.len(),
    };
    let mut control: Control = [0; 4];
    let mut header: libc::msghdr = unsafe { std::mem::zeroed() };
    header.msg_iov = &mut part;
    header.msg_iovlen = 1;
    if let Some(fd) = attached {
        header.msg_control = control.as_mut_ptr().cast();
        header.msg_controllen = unsafe { libc::CMSG_SPACE(FD_BYTES) } as _;
        unsafe {
            let entry = libc::CMSG_FIRSTHDR(&header);
            (*entry).cmsg_level = libc::SOL_SOCKET;
            (*entry).cmsg_type = libc::SCM_RIGHTS;
            (*entry).cmsg_len = libc::CMSG_LEN(FD_BYTES) as _;
            std::ptr::write_unaligned(libc::CMSG_DATA(entry).cast(), fd.as_raw_fd());
        }
    }
    let flags = flags | libc::MSG_NOSIGNAL;
    if unsafe { libc::sendmsg(socket.as_raw_fd(), &header, flags) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// The next message and its number, or None when the other end is gone.
pub fn receive(socket: &OwnedFd) -> std::io::Result<Option<(u64, Message, Option<OwnedFd>)>> {
    let mut data = vec![0u8; MAX_MESSAGE];
    let mut part = libc::iovec {
        iov_base: data.as_mut_ptr().cast(),
        iov_len: data.len(),
    };
    let mut control: Control = [0; 4];
    let mut header: libc::msghdr = unsafe { std::mem::zeroed() };
    header.msg_iov = &mut part;
    header.msg_iovlen = 1;
    header.msg_control = control.as_mut_ptr().cast();
    // Room for one descriptor: more are cut, closed by the kernel, and refused below.
    header.msg_controllen = unsafe { libc::CMSG_LEN(FD_BYTES) } as _;
    let length = loop {
        let n = unsafe { libc::recvmsg(socket.as_raw_fd(), &mut header, libc::MSG_CMSG_CLOEXEC) };
        if n >= 0 {
            break n as usize;
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != std::io::ErrorKind::Interrupted {
            return Err(error);
        }
    };
    let mut attached = None;
    unsafe {
        let entry = libc::CMSG_FIRSTHDR(&header);
        if !entry.is_null()
            && (*entry).cmsg_level == libc::SOL_SOCKET
            && (*entry).cmsg_type == libc::SCM_RIGHTS
        {
            let fd: libc::c_int = std::ptr::read_unaligned(libc::CMSG_DATA(entry).cast());
            attached = Some(OwnedFd::from_raw_fd(fd));
        }
    }
    if length == 0 {
        return Ok(None);
    }
    if header.msg_flags & (libc::MSG_TRUNC | libc::MSG_CTRUNC) != 0 {
        return Err(std::io::Error::other("holder message was cut"));
    }
    let Numbered { number, message } = serde_json::from_slice(&data[..length])?;
    Ok(Some((number, message, attached)))
}

/// Why a holder did not do what it was asked.
#[derive(Debug, PartialEq)]
pub enum Fault {
    /// It went with its game.
    Gone,
    /// No answer yet. It still has the message, and does it when it runs again.
    Slow,
    Refused(String),
    /// The socket failed, so whether it was done is not known.
    Broken(String),
}

/// A holder as the outer helper sees it.
pub struct Peer {
    socket: OwnedFd,
    asked: u64,
}
impl Peer {
    pub fn new(socket: OwnedFd) -> Self {
        Self { socket, asked: 0 }
    }

    /// Sends `message` without waiting; returns its number for `answer`.
    pub fn ask(&mut self, message: &Message, attached: Option<BorrowedFd>) -> Result<u64, Fault> {
        let number = self.asked + 1;
        send(&self.socket, number, message, attached, libc::MSG_DONTWAIT).map_err(fault)?;
        self.asked = number;
        Ok(number)
    }

    /// The answer to message `number`; what is left of earlier ones is dropped.
    pub fn answer(&self, number: u64, until: Instant) -> Result<(), Fault> {
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let mut ready = libc::pollfd {
                fd: self.socket.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // Rounded up, so a wait never ends just before its time.
            let wait = left.as_millis() as libc::c_int + i32::from(!left.is_zero());
            if unsafe { libc::poll(&mut ready, 1, wait) } <= 0 {
                if until <= Instant::now() {
                    return Err(Fault::Slow);
                }
                continue; // a signal
            }
            match receive(&self.socket).map_err(fault)? {
                None => return Err(Fault::Gone),
                Some((other, ..)) if other < number => {}
                Some((_, Message::Done | Message::Ready, _)) => return Ok(()),
                Some((_, Message::Failed { error }, _)) => return Err(Fault::Refused(error)),
                Some(_) => return Err(Fault::Broken("an answer of another kind".into())),
            }
        }
    }

    /// Waits for the holder's `Ready`, which has number 0.
    pub fn ready(&self, until: Instant) -> Result<(), Fault> {
        self.answer(0, until)
    }
}

fn fault(error: std::io::Error) -> Fault {
    match error.raw_os_error() {
        Some(libc::EPIPE | libc::ECONNRESET) => Fault::Gone,
        Some(libc::EAGAIN) => Fault::Slow,
        _ => Fault::Broken(error.to_string()),
    }
}
