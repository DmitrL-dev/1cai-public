//! In-process measurement for the Windows CI supervisor only.
//! Collect committed private bytes while editor commands are suspended.
#![cfg(all(windows, target_arch = "x86_64"))]
#![deny(unsafe_op_in_unsafe_fn)]

use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::{
    JobObjects::{IsProcessInJob, JobObjectBasicProcessIdList, QueryInformationJobObject},
    ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
    Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
};

const MAX_PROCESSES: usize = 256;
const TRIES: u64 = 16;

// JOBOBJECT_BASIC_PROCESS_ID_LIST has a variable-size trailing array.
#[repr(C)]
struct Members {
    assigned: u32,
    count: u32,
    ids: [usize; MAX_PROCESSES],
}

impl Members {
    fn sorted(&self) -> Option<Vec<u32>> {
        if self.assigned != self.count || self.count == 0 {
            return None;
        }
        let mut ids: Vec<_> = self
            .ids
            .get(..self.count as usize)?
            .iter()
            .map(|&v| u32::try_from(v))
            .collect::<Result<_, _>>()
            .ok()?;
        ids.sort_unstable();
        (ids[0] != 0 && ids.windows(2).all(|pair| pair[0] != pair[1])).then_some(ids)
    }
}

fn members(job: HANDLE) -> Option<Vec<u32>> {
    let mut list = Members {
        assigned: 0,
        count: 0,
        ids: [0; MAX_PROCESSES],
    };
    // SAFETY: the borrowed job remains live throughout this call. The API
    // receives the full size of an initialized C-layout output buffer.
    let ok = unsafe {
        QueryInformationJobObject(
            job,
            JobObjectBasicProcessIdList,
            (&raw mut list).cast(),
            size_of::<Members>() as u32,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return None;
    }
    list.sorted()
}

fn member(job: HANDLE, id: u32) -> Option<OwnedHandle> {
    // SAFETY: request only process counters and membership. A successful
    // OpenProcess transfers a non-inheritable handle to this owner.
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id) };
    if raw.is_null() {
        return None;
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut belongs = 0;
    // SAFETY: both handles are live and belongs is a writable BOOL.
    if unsafe { IsProcessInJob(handle.as_raw_handle(), job, &mut belongs) } == 0 || belongs == 0 {
        return None;
    }
    Some(handle)
}

fn current(job: HANDLE) -> Option<(u64, u64, u64)> {
    let start = members(job)?;
    // Keep the handles until the second enumeration. A process that exits
    // must not be replaced by a different process with the same identifier.
    let handles: Vec<_> = start
        .iter()
        .map(|&id| member(job, id))
        .collect::<Option<_>>()?;
    let mut total = 0u64;
    let mut largest = 0;
    for handle in &handles {
        let mut memory = PROCESS_MEMORY_COUNTERS_EX {
            cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
            ..Default::default()
        };
        // SAFETY: K32 accepts the extended structure when cb gives its
        // complete size. No process address or memory contents are read.
        let ok = unsafe {
            K32GetProcessMemoryInfo(handle.as_raw_handle(), (&raw mut memory).cast(), memory.cb)
        };
        if ok == 0 || memory.PrivateUsage == 0 {
            return None;
        }
        let bytes = memory.PrivateUsage as u64;
        total = total.checked_add(bytes)?;
        largest = largest.max(bytes);
    }
    (members(job)? == start).then_some((total, largest, handles.len() as u64))
}

/// # Safety
/// The supervisor must keep its Job handle live and supply five writable
/// u64 slots. No result is written if the group cannot be measured.
#[no_mangle]
pub unsafe extern "system" fn rentgen_job_memory(job: HANDLE, out: *mut [u64; 5]) -> i32 {
    if job.is_null() || out.is_null() {
        return 0;
    }
    let began = Instant::now();
    for attempt in 1..=TRIES {
        if let Some((total, largest, count)) = current(job) {
            let us = (began.elapsed().as_micros() as u64).max(1);
            // SAFETY: output capacity and lifetime are supplied by the caller.
            unsafe { out.write([total, largest, count, us, attempt]) };
            return 1;
        }
        if attempt < TRIES {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;
    use windows_sys::Win32::System::JobObjects::{
        CreateJobObjectW, JOBOBJECT_BASIC_PROCESS_ID_LIST,
    };

    #[test]
    fn sdk_layout_and_complete_unique_membership() {
        assert_eq!(
            offset_of!(Members, ids),
            offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList)
        );
        let mut m = Members {
            assigned: 2,
            count: 2,
            ids: [0; MAX_PROCESSES],
        };
        m.ids[..2].copy_from_slice(&[99, 11]);
        assert_eq!(m.sorted(), Some(vec![11, 99]));
        m.assigned = 3;
        assert!(m.sorted().is_none());
        m.assigned = 2;
        for invalid in [0, 99, u32::MAX as usize + 1] {
            m.ids[1] = invalid;
            assert!(m.sorted().is_none());
        }
        m.assigned = 257;
        m.count = 257;
        assert!(m.sorted().is_none());
    }

    #[test]
    fn never_sample_a_process_outside_the_owned_job() {
        // SAFETY: unnamed job with default options, closed by OwnedHandle.
        let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        assert!(!handle.is_null());
        let job = unsafe { OwnedHandle::from_raw_handle(handle) };
        assert!(members(job.as_raw_handle()).is_none());
        assert!(member(job.as_raw_handle(), std::process::id()).is_none());
    }

    #[test]
    fn absent_handle_produces_no_observation() {
        let mut data = [77; 5];
        assert_eq!(
            unsafe { rentgen_job_memory(std::ptr::null_mut(), &mut data) },
            0
        );
        assert_eq!(data, [77; 5]);
    }
}
