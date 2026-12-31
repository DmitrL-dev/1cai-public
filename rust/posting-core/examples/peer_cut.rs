//! Linux CI client for the fixed expense fixture. No configurable endpoint
//! or client-supplied command. The production binary has no fault switch.
#[cfg(target_os = "linux")]
mod linux {
    use rentgen_posting_core::history::Operation;
    use rentgen_posting_core::model::Line;
    use rentgen_posting_core::MAX_OPERATION;
    use std::io::{self, Read, Write};
    use std::mem::size_of;
    use std::net::Shutdown;
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    const PRIMARY: &str = "/box/link/expense.sock";
    const SECOND: &str = "/box/race/expense.sock";

    fn connect(endpoint: &'static str) -> Result<UnixStream, &'static str> {
        let stream = UnixStream::connect(endpoint).map_err(|_| "CONNECT_FAILED")?;
        let mut cred = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = size_of::<libc::ucred>() as libc::socklen_t;
        // SAFETY: the stream and both writable buffers live through the call.
        let rc = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut cred).cast(),
                &mut len,
            )
        };
        if rc != 0
            || len as usize != size_of::<libc::ucred>()
            || (cred.uid, cred.gid) != (22101, 22200)
        {
            return Err("UNEXPECTED_SERVER");
        }
        Ok(stream)
    }

    fn cut(stream: &mut UnixStream, request: &[u8]) -> io::Result<()> {
        stream.write_all(request)?;
        // The server needs EOF before dispatch. Disable its reply first.
        stream.shutdown(Shutdown::Read)?;
        stream.shutdown(Shutdown::Write)
    }

    fn synchronize(marker: &[u8]) -> Result<(), &'static str> {
        let mut stdout = io::stdout().lock();
        stdout
            .write_all(marker)
            .and_then(|_| stdout.flush())
            .map_err(|_| "SYNC_FAILED")?;
        let mut release = [0];
        io::stdin()
            .read_exact(&mut release)
            .map_err(|_| "SYNC_FAILED")?;
        if release != [b'+'] {
            return Err("SYNC_FAILED");
        }
        Ok(())
    }

    fn race(mut stream: UnixStream, request: &[u8]) -> Result<(), &'static str> {
        stream.write_all(request).map_err(|_| "SEND_FAILED")?;
        // Both peers must finish writing before either permits dispatch.
        synchronize(b"CONNECTED\n")?;
        stream
            .shutdown(Shutdown::Write)
            .map_err(|_| "SEND_FAILED")?;
        stream
            .set_read_timeout(Some(Duration::from_secs(12)))
            .map_err(|_| "RECEIVE_FAILED")?;
        // Only the single fixed receipt is expected. Preserve its wire bytes
        // for the comparison with a retry through the production client.
        let mut reply = Vec::new();
        stream
            .take((MAX_OPERATION + 1) as u64)
            .read_to_end(&mut reply)
            .map_err(|_| "RECEIVE_FAILED")?;
        if reply.is_empty() || reply.len() > MAX_OPERATION {
            return Err("RECEIVE_FAILED");
        }
        reply.push(b'\n');
        let mut stdout = io::stdout().lock();
        stdout
            .write_all(&reply)
            .and_then(|_| stdout.flush())
            .map_err(|_| "OUTPUT_FAILED")
    }

    // Keep both identities and operations fixed. Only the peer credentials
    // from the socket select the real grant in the warehouse service.
    fn quantity(uid: u32, cut_reply: bool) -> Result<(&'static str, Vec<u8>), &'static str> {
        let (endpoint, amount, id) = match (uid, cut_reply) {
            (22102, false) => (PRIMARY, 102500, "RACE"),
            (22103, false) => (SECOND, 107500, "RACE"),
            (22102, true) => (PRIMARY, 107500, "CUT-3"),
            _ => return Err("UNEXPECTED_CLIENT"),
        };
        let raw = serde_json::to_vec(&serde_json::json!({
            "action":"quantity", "document":"RN-001", "request_id":id,
            "expected_revision":1, "line":3, "new_milli":amount
        }))
        .map_err(|_| "BAD_FIXTURE")?;
        Ok((endpoint, raw))
    }

    fn cut_and_wait(mut stream: UnixStream, request: &[u8]) -> Result<(), &'static str> {
        cut(&mut stream, request).map_err(|_| "CUT_FAILED")?;
        // Keep the descriptor alive until a second UID's response proves
        // that the server has processed this connection and accepted another.
        synchronize(b"CUT\n")?;
        drop(stream);
        Ok(())
    }

    pub(super) fn run() -> Result<(), &'static str> {
        let mut args = std::env::args_os().skip(1);
        let mode = args.next().ok_or("BAD_MODE")?;
        let competition = mode == "race" || mode == "quantity";
        if args.next().is_some()
            || (!competition && mode != "complete" && mode != "truncated" && mode != "quantity-cut")
        {
            return Err("BAD_MODE");
        }
        // SAFETY: geteuid and getegid take no arguments and cannot fail.
        let (uid, gid) = unsafe { (libc::geteuid(), libc::getegid()) };
        if gid != 22200 || !(uid == 22102 || (uid == 22103 && competition)) {
            return Err("UNEXPECTED_CLIENT");
        }
        if mode == "quantity" || mode == "quantity-cut" {
            let lost = mode == "quantity-cut";
            let (endpoint, request) = quantity(uid, lost)?;
            let stream = connect(endpoint)?;
            return if lost {
                cut_and_wait(stream, &request)
            } else {
                race(stream, &request)
            };
        }
        let mut op: Operation = serde_json::from_slice(include_bytes!("../fixtures/issue.json"))
            .map_err(|_| "BAD_FIXTURE")?;
        if mode == "race" {
            op.request_id = "LAST".into();
            op.command.document = if uid == 22102 { "RN-002" } else { "RN-003" }.into();
            op.command.lines = vec![Line {
                sku: "CABLE".into(),
                milli: 5000,
            }];
        } else {
            op.request_id = "ORDER".into();
        }
        let mut request = serde_json::to_vec(&serde_json::json!({"action":"apply","operation":op}))
            .map_err(|_| "BAD_FIXTURE")?;
        if mode == "truncated" && request.pop() != Some(b'}') {
            return Err("BAD_FIXTURE");
        }
        let stream = connect(PRIMARY)?;
        if mode == "race" {
            return race(stream, &request);
        }
        cut_and_wait(stream, &request)
    }

    #[test]
    fn two_quantity_requests_share_only_the_revision_target_and_local_id() {
        for (uid, loss, channel, milli, id) in [
            (22102, false, PRIMARY, 102500, "RACE"),
            (22103, false, SECOND, 107500, "RACE"),
            (22102, true, PRIMARY, 107500, "CUT-3"),
        ] {
            let (endpoint, raw) = quantity(uid, loss).unwrap();
            assert_eq!(endpoint, channel);
            assert!(raw.len() < MAX_OPERATION);
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&raw).unwrap(),
                serde_json::json!({"action":"quantity","request_id":id,"document":"RN-001",
                    "expected_revision":1,"line":3,"new_milli":milli})
            );
        }
        assert!(quantity(22103, true).is_err());
        assert!(quantity(22101, false).is_err());
    }

    #[test]
    fn peer_receives_all_bytes_and_eof_but_cannot_reply() {
        let (mut client, mut peer) = UnixStream::pair().unwrap();
        cut(&mut client, b"request").unwrap();
        let mut received = Vec::new();
        peer.read_to_end(&mut received).unwrap();
        assert_eq!(received, b"request");
        assert_eq!(
            peer.write_all(b"reply").unwrap_err().kind(),
            io::ErrorKind::BrokenPipe
        );
    }
}

#[cfg(target_os = "linux")]
fn main() {
    if let Err(code) = linux::run() {
        eprintln!("{code}");
        std::process::exit(2);
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {}
