use std::collections::BTreeSet;
use std::ffi::{c_int, c_void};
use std::net::{Ipv4Addr, Ipv6Addr};

const PROC_PIDLISTFDS: c_int = 1;
const PROX_FDTYPE_SOCKET: u32 = 2;
const PROC_PIDFDSOCKETINFO: c_int = 3;
const SOCKINFO_TCP: i32 = 2;
const TSI_S_LISTEN: i32 = 1;
const INI_IPV4: u8 = 0x1;
const INI_IPV6: u8 = 0x2;

// Verified arm64-apple-darwin ABI layout from <sys/proc_info.h>
const SOCKET_FDINFO_SIZE: usize = 792;
const OFF_SOI_KIND: usize = 256;
const OFF_INSI_LPORT: usize = 268;
const OFF_INSI_VFLAG: usize = 288;
const OFF_INA_6: usize = 312;
const OFF_INA_46_ADDR4: usize = 324;
const OFF_TCPSI_STATE: usize = 344;

#[repr(C, align(8))]
struct RawSocketFdInfo([u8; SOCKET_FDINFO_SIZE]);

impl Default for RawSocketFdInfo {
    fn default() -> Self {
        Self([0u8; SOCKET_FDINFO_SIZE])
    }
}

/// Enumerate all TCP LISTEN `(port, bind_addr)` sockets owned by `pid` via native `libproc`
/// reusing `fd_buf` across PIDs to avoid repeated heap allocations.
pub fn collect_pid_listening_ports(
    pid: i32,
    fd_buf: &mut Vec<libc::proc_fdinfo>,
) -> Vec<(u16, String)> {
    let fd_size = std::mem::size_of::<libc::proc_fdinfo>() as c_int;
    let buf_bytes = unsafe { libc::proc_pidinfo(pid, PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
    if buf_bytes <= 0 {
        return Vec::new();
    }

    let needed = (buf_bytes / fd_size) as usize + 16;
    if fd_buf.len() < needed {
        fd_buf.resize(
            needed,
            libc::proc_fdinfo {
                proc_fd: 0,
                proc_fdtype: 0,
            },
        );
    }
    let actual_bytes = unsafe {
        libc::proc_pidinfo(
            pid,
            PROC_PIDLISTFDS,
            0,
            fd_buf.as_mut_ptr() as *mut c_void,
            (fd_buf.len() as c_int) * fd_size,
        )
    };
    if actual_bytes <= 0 {
        return Vec::new();
    }

    let count = ((actual_bytes / fd_size) as usize).min(fd_buf.len());
    let mut found: BTreeSet<(u16, String)> = BTreeSet::new();
    let mut sinfo = RawSocketFdInfo::default();

    for fd in &fd_buf[..count] {
        if fd.proc_fdtype != PROX_FDTYPE_SOCKET {
            continue;
        }
        let ret = unsafe {
            libc::proc_pidfdinfo(
                pid,
                fd.proc_fd,
                PROC_PIDFDSOCKETINFO,
                sinfo.0.as_mut_ptr() as *mut c_void,
                SOCKET_FDINFO_SIZE as c_int,
            )
        };
        if ret != SOCKET_FDINFO_SIZE as c_int {
            continue;
        }

        let b = &sinfo.0;
        let soi_kind = i32::from_ne_bytes([
            b[OFF_SOI_KIND],
            b[OFF_SOI_KIND + 1],
            b[OFF_SOI_KIND + 2],
            b[OFF_SOI_KIND + 3],
        ]);
        if soi_kind != SOCKINFO_TCP {
            continue;
        }

        let tcp_state = i32::from_ne_bytes([
            b[OFF_TCPSI_STATE],
            b[OFF_TCPSI_STATE + 1],
            b[OFF_TCPSI_STATE + 2],
            b[OFF_TCPSI_STATE + 3],
        ]);
        if tcp_state != TSI_S_LISTEN {
            continue;
        }

        // macOS stores insi_lport in network byte order in the lower 16 bits of the int
        let raw_lport = i32::from_ne_bytes([
            b[OFF_INSI_LPORT],
            b[OFF_INSI_LPORT + 1],
            b[OFF_INSI_LPORT + 2],
            b[OFF_INSI_LPORT + 3],
        ]);
        let port = u16::from_be((raw_lport & 0xffff) as u16);
        if port == 0 {
            continue;
        }

        let vflag = b[OFF_INSI_VFLAG];
        let bind_addr = if (vflag & INI_IPV4) != 0 {
            let ip = Ipv4Addr::new(
                b[OFF_INA_46_ADDR4],
                b[OFF_INA_46_ADDR4 + 1],
                b[OFF_INA_46_ADDR4 + 2],
                b[OFF_INA_46_ADDR4 + 3],
            );
            ip.to_string()
        } else if (vflag & INI_IPV6) != 0 {
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&b[OFF_INA_6..OFF_INA_6 + 16]);
            Ipv6Addr::from(octets).to_string()
        } else {
            "*".to_string()
        };

        found.insert((port, bind_addr));
    }

    found.into_iter().collect()
}
