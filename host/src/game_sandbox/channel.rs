//! Messages between the outer helper and a holder: JSON on a sequenced socket pair, each with at
//! most one descriptor. The holder answers every message.
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::time::Duration;

const MAX_MESSAGE: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Message {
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

/// How long an answer may take before the other end counts as gone.
pub fn limit(socket: &OwnedFd, time: Duration) -> Result<()> {
    let value = libc::timeval {
        tv_sec: time.as_secs() as _,
        tv_usec: time.subsec_micros() as _,
    };
    for option in [libc::SO_RCVTIMEO, libc::SO_SNDTIMEO] {
        let rc = unsafe {
            libc::setsockopt(
                socket.as_raw_fd(),
                libc::SOL_SOCKET,
                option,
                (&raw const value).cast(),
                std::mem::size_of_val(&value) as _,
            )
        };
        ensure!(
            rc == 0,
            "holder socket: {}",
            std::io::Error::last_os_error()
        );
    }
    Ok(())
}

/// Room for one descriptor's control message, aligned for its header.
type Control = [u64; 4];
const FD_BYTES: u32 = std::mem::size_of::<libc::c_int>() as u32;

pub fn send(socket: &OwnedFd, message: &Message, attached: Option<BorrowedFd>) -> Result<()> {
    let mut data = serde_json::to_vec(message)?;
    ensure!(data.len() <= MAX_MESSAGE, "holder message is too long");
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
    let sent = unsafe { libc::sendmsg(socket.as_raw_fd(), &header, libc::MSG_NOSIGNAL) };
    ensure!(sent >= 0, "holder: {}", std::io::Error::last_os_error());
    Ok(())
}

/// The next message, or None when the other end is gone.
pub fn receive(socket: &OwnedFd) -> Result<Option<(Message, Option<OwnedFd>)>> {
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
    header.msg_controllen = std::mem::size_of_val(&control) as _;
    let length = loop {
        let n = unsafe { libc::recvmsg(socket.as_raw_fd(), &mut header, libc::MSG_CMSG_CLOEXEC) };
        if n >= 0 {
            break n as usize;
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != std::io::ErrorKind::Interrupted {
            bail!("holder: {error}");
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
    ensure!(
        header.msg_flags & (libc::MSG_TRUNC | libc::MSG_CTRUNC) == 0,
        "holder message was cut"
    );
    Ok(Some((serde_json::from_slice(&data[..length])?, attached)))
}

/// Sends `message` and waits for its answer.
pub fn ask(socket: &OwnedFd, message: &Message, attached: Option<BorrowedFd>) -> Result<Answer> {
    send(socket, message, attached)?;
    Ok(match receive(socket)? {
        Some((Message::Done, _)) => Answer::Done,
        Some((Message::Failed { error }, _)) => Answer::Failed(error),
        Some(_) => bail!("the holder answered something else"),
        None => bail!("the holder is gone"),
    })
}

/// A refusal keeps the holder; any other failure means that it is gone.
#[derive(Debug, PartialEq)]
pub enum Answer {
    Done,
    Failed(String),
}
