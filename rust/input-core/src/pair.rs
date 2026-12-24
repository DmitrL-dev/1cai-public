//! Bind two named files to the same checked ZIP in memory. No file paths
//! are opened and no part of the input is extracted to a directory.
use super::{check_deadline, decode_members, preflight, ErrorCode, Result};
use std::time::Instant;

/// The input is a previously authenticated, bounded byte slice. File limits
/// apply to declared sizes before inflation and to decoded bytes in the same
/// decoder used by the Linux sidecar. Results follow request order.
pub fn read_pair(
    bytes: &[u8],
    first: (&str, usize),
    second: (&str, usize),
    deadline: Instant,
) -> Result<[Box<[u8]>; 2]> {
    check_deadline(deadline)?;
    if first.0 == second.0 {
        return Err(ErrorCode::InvalidRequest);
    }
    let members = preflight(bytes, deadline)?;
    if members.len() != 2 || members.iter().any(|v| v.directory) {
        return Err(ErrorCode::InvalidArchive);
    }
    for (name, limit) in [first, second] {
        let item = members
            .iter()
            .find(|v| v.path == name)
            .ok_or(ErrorCode::InvalidArchive)?;
        if item.size > limit {
            return Err(ErrorCode::LimitExceeded);
        }
    }
    let (mut entries, _, _) = decode_members(bytes, deadline, &members)?;
    let right = entries.pop().ok_or(ErrorCode::InvalidArchive)?;
    let left = entries.pop().ok_or(ErrorCode::InvalidArchive)?;
    let [a, b] = if left.info.path == first.0 {
        [left, right]
    } else {
        [right, left]
    };
    if a.info.path != first.0 || b.info.path != second.0 || !entries.is_empty() {
        return Err(ErrorCode::InvalidArchive);
    }
    check_deadline(deadline)?;
    Ok([a.bytes, b.bytes])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::fixture;
    use std::time::Duration;

    #[test]
    fn pair_is_exact_order_independent_and_bounded() {
        let files: [(&str, &[u8]); 2] = [("right", b"34"), ("left", b"1")];
        let limit = Instant::now() + Duration::from_secs(10);
        let a = ("left", 1);
        let b = ("right", 2);
        for compressed in [true, false] {
            for descriptor in [true, false] {
                let raw = fixture(&files, compressed, descriptor);
                let [one, two] = read_pair(&raw, a, b, limit).unwrap();
                assert_eq!(&*one, b"1");
                assert_eq!(&*two, b"34");
                assert_eq!(
                    read_pair(&raw, a, ("right", 1), limit),
                    Err(ErrorCode::LimitExceeded)
                );
                assert_eq!(read_pair(&raw, a, a, limit), Err(ErrorCode::InvalidRequest));
                assert_eq!(
                    read_pair(&raw, ("Left", 1), b, limit),
                    Err(ErrorCode::InvalidArchive)
                );
                assert_eq!(
                    read_pair(&raw, a, b, Instant::now()),
                    Err(ErrorCode::DeadlineExceeded)
                );
            }
        }
        let extra = fixture(&[files[1], ("other", b"?"), files[0]], false, false);
        assert_eq!(
            read_pair(&extra, a, b, limit),
            Err(ErrorCode::InvalidArchive)
        );
    }
}
